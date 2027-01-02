//! The OpenAI Chat Completions shape, both ways: the llama.cpp server, most
//! providers and the device's own endpoint speak it. Requests are written
//! from the internal shape (backend.rs); streamed answers are read back
//! into events, tool calls gathered from their pieces. Everything read is
//! bounded: a model's or a provider's answer is not trusted to be small.
use commonty_ai_runtime::backend::{Event, Finish, Job, Limits, Message, Part, Role, Tool, ToolCall, Usage};
use serde_json::{json, Map, Value};

/// At most this many bytes in one streamed line, and in tool arguments
pub const MOST_LINE: usize = 4 * 1024 * 1024;
pub const MOST_TOOL_CALLS: usize = 64;

pub fn role(r: Role) -> &'static str {
    match r {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    }
}

pub fn message(m: &Message) -> Value {
    let mut o = Map::new();
    o.insert("role".into(), json!(role(m.role)));
    let content = if m.has_images() {
        Value::Array(
            m.parts
                .iter()
                .map(|p| match p {
                    Part::Text { text } => json!({ "type": "text", "text": text }),
                    Part::Image { mime, data } => json!({ "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{data}") } }),
                })
                .collect(),
        )
    } else {
        json!(m.joined())
    };
    o.insert("content".into(), content);
    if !m.tool_calls.is_empty() {
        o.insert(
            "tool_calls".into(),
            m.tool_calls
                .iter()
                .map(|c| json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } }))
                .collect(),
        );
    }
    if let Some(id) = &m.tool_call_id {
        o.insert("tool_call_id".into(), json!(id));
    }
    Value::Object(o)
}

pub fn tool(t: &Tool) -> Value {
    json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } })
}

/// A streaming chat request's body; `model` is the provider's or engine's name
pub fn request(model: &str, messages: &[Message], tools: &[Tool], limits: &Limits) -> Value {
    let mut o = Map::new();
    o.insert("model".into(), json!(model));
    o.insert("messages".into(), messages.iter().map(message).collect());
    o.insert("stream".into(), json!(true));
    o.insert("stream_options".into(), json!({ "include_usage": true }));
    o.insert("max_tokens".into(), json!(limits.max_output));
    if let Some(t) = limits.temperature {
        o.insert("temperature".into(), json!(t));
    }
    if let Some(p) = limits.top_p {
        o.insert("top_p".into(), json!(p));
    }
    if let Some(s) = limits.seed {
        o.insert("seed".into(), json!(s));
    }
    if !tools.is_empty() {
        o.insert("tools".into(), tools.iter().map(tool).collect());
    }
    Value::Object(o)
}

pub fn job_request(model: &str, job: &Job) -> Option<Value> {
    match job {
        Job::Generate { messages, tools, limits, .. } => Some(request(model, messages, tools, limits)),
        _ => None,
    }
}

/// Reads a stream of `data:` lines into events
#[derive(Default)]
pub struct Stream {
    calls: Vec<(String, String, String)>,
    pub usage: Usage,
    pub finish: Option<Finish>,
    pub done: bool,
    /// the provider's id for the answer
    pub id: Option<String>,
}

impl Stream {
    /// One line of the stream; events to pass on
    pub fn line(&mut self, line: &str) -> Result<Vec<Event>, String> {
        if line.len() > MOST_LINE {
            return Err("a streamed line too long".into());
        }
        let Some(data) = line.strip_prefix("data:") else { return Ok(vec![]) };
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(self.flush());
        }
        let v: Value = serde_json::from_str(data).map_err(|e| format!("a streamed answer that is not JSON: {e}"))?;
        if let Some(err) = v.get("error") {
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("the model's server failed");
            // whole: whoever asked takes the key out before it is cut
            return Err(msg.into());
        }
        if self.id.is_none() {
            self.id = v.get("id").and_then(Value::as_str).map(|s| s.chars().take(128).collect());
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0).min(u64::from(u32::MAX)) as u32;
            self.usage = Usage { prompt: n("prompt_tokens"), output: n("completion_tokens") };
        }
        let mut out = vec![];
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else { return Ok(out) };
        if let Some(delta) = choice.get("delta").or_else(|| choice.get("message")) {
            // what it thinks comes beside the answer; Mistral sends both as parts of the content
            let some = |v: &Value| v.as_str().is_some_and(|t| !t.is_empty());
            let parts = delta["content"].as_array().map(Vec::as_slice).unwrap_or_default();
            if some(&delta["reasoning_content"]) || some(&delta["reasoning"]) || parts.iter().any(|p| p["type"] == "thinking") {
                out.push(Event::Thinking);
            }
            let text: String = delta["content"].as_str().into_iter().chain(parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str())).collect();
            if !text.is_empty() {
                out.push(Event::Text { text });
            }
            if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for c in calls {
                    let i = c.get("index").and_then(Value::as_u64).unwrap_or(self.calls.len() as u64) as usize;
                    if i >= MOST_TOOL_CALLS {
                        return Err("too many tool calls".into());
                    }
                    while self.calls.len() <= i {
                        self.calls.push(Default::default());
                    }
                    let slot = &mut self.calls[i];
                    if let Some(id) = c.get("id").and_then(Value::as_str) {
                        slot.0 = id.chars().take(128).collect();
                    }
                    if let Some(f) = c.get("function") {
                        if let Some(n) = f.get("name").and_then(Value::as_str) {
                            slot.1.push_str(n);
                        }
                        if let Some(a) = f.get("arguments").and_then(Value::as_str) {
                            slot.2.push_str(a);
                        }
                    }
                    if slot.1.len() > 256 || slot.2.len() > MOST_LINE {
                        return Err("a tool call too long".into());
                    }
                }
            }
        }
        if let Some(r) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(match r {
                "length" => Finish::Length,
                "tool_calls" | "function_call" => Finish::ToolCalls,
                _ => Finish::Stop,
            });
            out.extend(self.flush());
        }
        Ok(out)
    }

    fn flush(&mut self) -> Vec<Event> {
        self.calls
            .drain(..)
            .enumerate()
            .filter(|(_, (_, name, _))| !name.is_empty())
            .map(|(i, (id, name, arguments))| Event::ToolCall {
                call: ToolCall { id: if id.is_empty() { format!("call_{i}") } else { id }, name, arguments },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_carries_images_tools_and_tool_answers() {
        let m = vec![
            Message { role: Role::User, parts: vec![Part::Text { text: "what".into() }, Part::Image { mime: "image/png".into(), data: "AAAA".into() }], tool_calls: vec![], tool_call_id: None },
            Message { role: Role::Assistant, parts: vec![], tool_calls: vec![ToolCall { id: "c1".into(), name: "web_search".into(), arguments: "{}".into() }], tool_call_id: None },
            Message { role: Role::Tool, parts: vec![Part::Text { text: "r".into() }], tool_calls: vec![], tool_call_id: Some("c1".into()) },
        ];
        let t = vec![Tool { name: "web_search".into(), description: "d".into(), parameters: json!({"type":"object"}) }];
        let v = request("m", &m, &t, &Limits { seed: Some(3), ..Default::default() });
        assert_eq!(v["messages"][0]["content"][1]["image_url"]["url"], "data:image/png;base64,AAAA");
        assert_eq!(v["messages"][1]["tool_calls"][0]["function"]["name"], "web_search");
        assert_eq!(v["messages"][2]["tool_call_id"], "c1");
        assert_eq!(v["tools"][0]["function"]["name"], "web_search");
        assert_eq!(v["seed"], 3);
        assert_eq!(v["stream"], true);
    }

    #[test]
    fn a_stream_gives_text_gathered_tool_calls_usage_and_the_end() {
        let mut s = Stream::default();
        let mut ev = vec![];
        for l in [
            r#"data: {"id":"x1","choices":[{"delta":{"content":"Hel"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"lo"}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"web_","arguments":"{\"q\":"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"search","arguments":"\"x\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":7,"completion_tokens":3}}"#,
            ": keep-alive",
            "data: [DONE]",
        ] {
            ev.extend(s.line(l).unwrap());
        }
        assert_eq!(
            ev,
            vec![
                Event::Text { text: "Hel".into() },
                Event::Text { text: "lo".into() },
                Event::ToolCall { call: ToolCall { id: "c".into(), name: "web_search".into(), arguments: "{\"q\":\"x\"}".into() } },
            ]
        );
        assert_eq!(s.usage, Usage { prompt: 7, output: 3 });
        assert_eq!((s.finish, s.done, s.id.as_deref()), (Some(Finish::ToolCalls), true, Some("x1")));
    }

    #[test]
    fn errors_and_garbage_in_a_stream_are_errors_and_bounded() {
        let mut s = Stream::default();
        assert_eq!(s.line(r#"data: {"error":{"message":"overloaded"}}"#).unwrap_err(), "overloaded");
        assert!(s.line("data: {not json").is_err());
        assert!(s.line(&format!("data: {}", "x".repeat(MOST_LINE))).is_err());
        let many = format!(r#"data: {{"choices":[{{"delta":{{"tool_calls":[{{"index":{MOST_TOOL_CALLS},"function":{{"name":"a"}}}}]}}}}]}}"#);
        assert!(s.line(&many).is_err());
    }
}
