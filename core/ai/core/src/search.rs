//! Web search by the provider a chat asks (docs/design/ai.md, Web search with
//! citations): Anthropic's own tool in its Messages, OpenAI's in its Responses.
//! What it found is cited in the words by a link, and kept as the answer's sources.
use crate::oai;
use commonty_ai_runtime::backend::{Event, Finish, Limits, Message, Part, Role, Usage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// As their documentation (Anthropic) and client library (OpenAI) had them on 2026-12-28
const ANTHROPIC: &str = "web_search_20250305";
const OPENAI: &str = "web_search";
/// Searches for one answer: each is paid with the person's key
const MOST_SEARCHES: u32 = 5;
/// Sources kept of one answer
pub const MOST_SOURCES: usize = 50;
/// What a paused answer may hold before it is sent back
const MOST_HELD: usize = 16 * 1024 * 1024;

/// A page an answer cites
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    #[serde(default)]
    pub title: String,
}

/// Providers whose search is used
pub fn has(provider: &str) -> bool {
    matches!(provider, "anthropic" | "openai")
}

/// A page's address as it can stand in a link; None: not one of the web's
fn address(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.contains('@') || url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\"\\`".contains(c)) {
        return None;
    }
    Some(url.replace('(', "%28").replace(')', "%29"))
}

fn event(url: &str, title: &str) -> Option<Event> {
    Some(Event::Source { url: address(url)?, title: title.chars().filter(|c| !c.is_control()).take(200).collect() })
}

/// The citations of a stretch of an Anthropic answer, told at its end as links by number
#[derive(Default)]
pub struct Cited {
    all: Vec<String>,
    here: Vec<usize>,
}

impl Cited {
    pub fn add(&mut self, c: &Value) -> Option<Event> {
        let e = event(c["url"].as_str()?, c["title"].as_str().unwrap_or(""))?;
        let Event::Source { url, .. } = &e else { return None };
        let had = self.all.iter().position(|u| u == url);
        if had.is_none() && self.all.len() == MOST_SOURCES {
            return None;
        }
        let i = had.unwrap_or_else(|| {
            self.all.push(url.clone());
            self.all.len() - 1
        });
        if !self.here.contains(&i) {
            self.here.push(i);
        }
        had.is_none().then_some(e)
    }

    pub fn end(&mut self) -> Option<Event> {
        let text: String = self.here.drain(..).map(|i| format!(" [{}]({})", i + 1, self.all[i])).collect();
        (!text.is_empty()).then_some(Event::Text { text })
    }
}

/// Added to an Anthropic request that may search
pub fn anthropic(body: &mut Value) {
    let tool = json!({ "type": ANTHROPIC, "name": "web_search", "max_uses": MOST_SEARCHES });
    match body["tools"].as_array_mut() {
        Some(t) => t.push(tool),
        None => body["tools"] = json!([tool]),
    }
}

/// An Anthropic answer's blocks as they came: one that pauses is sent back
/// unchanged and goes on from there
#[derive(Default)]
pub struct Whole {
    blocks: Vec<Value>,
    typed: Vec<String>,
    held: usize,
}

impl Whole {
    pub fn see(&mut self, v: &Value, line: usize) -> Result<(), String> {
        let i = v["index"].as_u64().unwrap_or(0) as usize;
        self.held += line;
        if self.held > MOST_HELD {
            return Err("an answer too long".into());
        }
        match v["type"].as_str().unwrap_or("") {
            "content_block_start" if i == self.blocks.len() => {
                self.blocks.push(v["content_block"].clone());
                self.typed.push(String::new());
            }
            "content_block_delta" => {
                let (Some(b), d) = (self.blocks.get_mut(i), &v["delta"]) else { return Ok(()) };
                let mut on = |k: &str, new: &Value| b[k] = json!(format!("{}{}", b[k].as_str().unwrap_or(""), new.as_str().unwrap_or("")));
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => on("text", &d["text"]),
                    "thinking_delta" => on("thinking", &d["thinking"]),
                    "signature_delta" => on("signature", &d["signature"]),
                    "input_json_delta" => self.typed[i].push_str(d["partial_json"].as_str().unwrap_or("")),
                    "citations_delta" => match b["citations"].as_array_mut() {
                        Some(c) => c.push(d["citation"].clone()),
                        None => b["citations"] = json!([d["citation"]]),
                    },
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let (Some(b), Some(t)) = (self.blocks.get_mut(i), self.typed.get(i).filter(|t| !t.is_empty())) {
                    b["input"] = serde_json::from_str(t).map_err(|_| "a tool call that is not JSON")?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn message(self) -> Value {
        json!({ "role": "assistant", "content": self.blocks })
    }
}

/// OpenAI's Responses body: its chat completions do not search
pub fn responses_body(model: &str, messages: &[Message], limits: &Limits) -> Result<Value, String> {
    let (mut told, mut input) = (vec![], vec![]);
    for m in messages {
        let kind = match m.role {
            Role::System => {
                told.push(m.joined());
                continue;
            }
            Role::Tool => return Err("a search is asked without other tools".into()),
            Role::User => "input_text",
            Role::Assistant => "output_text",
        };
        let content: Vec<Value> = m
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::Text { text } if text.is_empty() => None,
                Part::Text { text } => Some(json!({ "type": kind, "text": text })),
                Part::Image { mime, data } => Some(json!({ "type": "input_image", "image_url": format!("data:{mime};base64,{data}") })),
            })
            .collect();
        if !content.is_empty() {
            input.push(json!({ "type": "message", "role": oai::role(m.role), "content": content }));
        }
    }
    // without a place it would search as from the United States
    let tool = json!({ "type": OPENAI, "user_location": { "type": "approximate" } });
    let mut body = json!({ "model": model, "input": input, "store": false, "stream": true, "max_output_tokens": limits.max_output, "tools": [tool] });
    if !told.is_empty() {
        body["instructions"] = json!(told.join("\n\n"));
    }
    Ok(body)
}

/// The Responses' streamed events into ours
#[derive(Default)]
pub struct Responses {
    cited: Vec<String>,
    pub usage: Usage,
    pub finish: Option<Finish>,
    pub done: bool,
    pub id: Option<String>,
}

impl Responses {
    pub fn line(&mut self, line: &str) -> Result<Vec<Event>, String> {
        if line.len() > oai::MOST_LINE {
            return Err("a streamed line too long".into());
        }
        let Some(data) = line.strip_prefix("data:").map(str::trim).filter(|d| *d != "[DONE]") else { return Ok(vec![]) };
        let v: Value = serde_json::from_str(data).map_err(|e| format!("a streamed answer that is not JSON: {e}"))?;
        let of = &v["response"];
        if self.id.is_none() {
            self.id = of["id"].as_str().map(|s| s.chars().take(128).collect());
        }
        let failed = |e: &Value| e["message"].as_str().unwrap_or("the provider failed").to_string();
        let one = match v["type"].as_str().unwrap_or("") {
            "response.output_text.delta" | "response.refusal.delta" => v["delta"].as_str().filter(|t| !t.is_empty()).map(|t| Event::Text { text: t.into() }),
            "response.output_item.added" if v["item"]["type"] == "reasoning" => Some(Event::Thinking),
            "response.output_item.added" if v["item"]["type"] == "web_search_call" => Some(Event::Searching),
            // its words have the link already
            "response.output_text.annotation.added" if v["annotation"]["type"] == "url_citation" => {
                let a = &v["annotation"];
                event(a["url"].as_str().unwrap_or(""), a["title"].as_str().unwrap_or("")).filter(|e| match e {
                    Event::Source { url, .. } if self.cited.len() < MOST_SOURCES && !self.cited.contains(url) => {
                        self.cited.push(url.clone());
                        true
                    }
                    _ => false,
                })
            }
            t @ ("response.completed" | "response.incomplete") => {
                let n = |k: &str| of["usage"][k].as_u64().unwrap_or(0).min(u32::MAX.into()) as u32;
                self.usage = Usage { prompt: n("input_tokens"), output: n("output_tokens") };
                self.finish = Some(if t == "response.completed" { Finish::Stop } else { Finish::Length });
                self.done = true;
                None
            }
            "response.failed" => return Err(failed(&of["error"])),
            "error" => return Err(failed(if v["error"].is_object() { &v["error"] } else { &v })),
            _ => None,
        };
        Ok(one.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_of_the_web_is_a_source_and_its_address_stands_in_a_link() {
        assert_eq!(address("https://en.wikipedia.org/wiki/Mercury_(planet)").unwrap(), "https://en.wikipedia.org/wiki/Mercury_%28planet%29");
        for no in ["javascript:alert(1)", "file:///etc/passwd", "https://", "https://a@b.example/", "https://a.example/x y", "https://a.example/\u{7}", "commonty://x", "//a.example"] {
            assert_eq!(address(no), None, "{no}");
        }
    }

    #[test]
    fn openai_is_asked_without_keeping_anything_and_its_citations_are_sources() {
        let ask = [Message::text(Role::System, "be brief"), Message::text(Role::User, "hi"), Message::text(Role::Assistant, ""), Message::text(Role::User, "news?")];
        let b = responses_body("m", &ask, &Limits { max_output: 9, ..Default::default() }).unwrap();
        assert_eq!((&b["store"], &b["instructions"], &b["max_output_tokens"], b["input"].as_array().unwrap().len()), (&json!(false), &json!("be brief"), &json!(9), 2));
        assert_eq!(b["tools"][0]["type"], "web_search");
        let mut s = Responses::default();
        let mut line = |v: Value| s.line(&format!("data: {v}")).unwrap();
        assert_eq!(line(json!({ "type": "response.output_item.added", "item": { "type": "web_search_call" } })), [Event::Searching]);
        let cite = json!({ "type": "response.output_text.annotation.added", "annotation": { "type": "url_citation", "url": "https://a.example/1", "title": "One" } });
        assert_eq!(line(cite.clone()), [Event::Source { url: "https://a.example/1".into(), title: "One".into() }]);
        assert_eq!(line(cite), []);
        assert_eq!(line(json!({ "type": "response.completed", "response": { "id": "r", "usage": { "input_tokens": 3, "output_tokens": 4 } } })), []);
        assert_eq!((s.done, s.usage, s.id.as_deref()), (true, Usage { prompt: 3, output: 4 }, Some("r")));
        assert_eq!(Responses::default().line(r#"data: {"type":"response.failed","response":{"error":{"message":"no"}}}"#).unwrap_err(), "no");
    }
}
