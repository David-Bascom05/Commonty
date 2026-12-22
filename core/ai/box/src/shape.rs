//! The front's fixed shape (docs/design/ai.md, Box inference service): every
//! request is checked and rewritten before it reaches llama-server, so the
//! engine's own HTTP and JSON parsing sees only what this code made. No
//! client field passes through: anything not named here is dropped, and
//! anything out of bounds is refused.
use serde_json::{json, Value};

pub const MAX_MESSAGES: usize = 256;
pub const MAX_TEXT: usize = 1 << 20;
pub const MAX_TOKENS: u64 = 32_768;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotAnObject,
    NoMessages,
    TooManyMessages,
    BadRole,
    BadText,
    TooLong,
    BadNumber(&'static str),
}

fn number(v: &Value, key: &'static str, lo: f64, hi: f64) -> Result<Option<f64>, Refused> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(n) => match n.as_f64() {
            Some(x) if x.is_finite() && x >= lo && x <= hi => Ok(Some(x)),
            _ => Err(Refused::BadNumber(key)),
        },
    }
}

/// The request llama-server gets: only these fields, in this shape
pub fn rewrite(request: &Value) -> Result<Value, Refused> {
    let obj = request.as_object().ok_or(Refused::NotAnObject)?;
    let messages = obj.get("messages").and_then(Value::as_array).ok_or(Refused::NoMessages)?;
    if messages.is_empty() {
        return Err(Refused::NoMessages);
    }
    if messages.len() > MAX_MESSAGES {
        return Err(Refused::TooManyMessages);
    }
    let mut total = 0usize;
    let mut out = Vec::with_capacity(messages.len());
    for m in messages {
        let role = match m.get("role").and_then(Value::as_str) {
            Some(r @ ("system" | "user" | "assistant")) => r,
            _ => return Err(Refused::BadRole),
        };
        // text only: no tool calls, images or other parts reach the engine here
        let text = m.get("content").and_then(Value::as_str).ok_or(Refused::BadText)?;
        total += text.len();
        if total > MAX_TEXT {
            return Err(Refused::TooLong);
        }
        out.push(json!({ "role": role, "content": text }));
    }
    let mut body = json!({
        "model": "model",
        "messages": out,
        "stream": obj.get("stream").and_then(Value::as_bool).unwrap_or(false),
        "cache_prompt": false,
    });
    if let Some(n) = number(request, "max_tokens", 1.0, MAX_TOKENS as f64)? {
        body["max_tokens"] = json!(n as u64);
    }
    if let Some(t) = number(request, "temperature", 0.0, 2.0)? {
        body["temperature"] = json!(t);
    }
    if let Some(p) = number(request, "top_p", 0.0, 1.0)? {
        body["top_p"] = json!(p);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(extra: Value) -> Value {
        let mut r = json!({ "messages": [{ "role": "user", "content": "hi" }] });
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        r
    }

    #[test]
    fn only_the_named_fields_reach_the_engine() {
        let r = ok(json!({
            "id_slot": 3, "cache_prompt": true, "logit_bias": {"1": 9}, "grammar": "root ::= x",
            "n_predict": 99999999, "slot_id": 1, "model": "anything", "stop": ["x"], "temperature": 0.5
        }));
        let b = rewrite(&r).unwrap();
        let mut keys: Vec<_> = b.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["cache_prompt", "messages", "model", "stream", "temperature"]);
        assert_eq!(b["cache_prompt"], false, "a client never turns on prompt reuse");
        assert_eq!(b["model"], "model");
    }

    #[test]
    fn a_message_carries_a_known_role_and_text_only() {
        let bad_role = json!({ "messages": [{ "role": "tool", "content": "x" }] });
        assert_eq!(rewrite(&bad_role), Err(Refused::BadRole));
        let parts = json!({ "messages": [{ "role": "user", "content": [{ "type": "image_url" }] }] });
        assert_eq!(rewrite(&parts), Err(Refused::BadText));
        let extra = json!({ "messages": [{ "role": "user", "content": "x", "tool_calls": [1], "name": "n" }] });
        assert_eq!(rewrite(&extra).unwrap()["messages"][0], json!({ "role": "user", "content": "x" }));
    }

    #[test]
    fn sizes_and_numbers_are_bounded() {
        assert_eq!(rewrite(&json!([])), Err(Refused::NotAnObject));
        assert_eq!(rewrite(&json!({ "messages": [] })), Err(Refused::NoMessages));
        let many = json!({ "messages": vec![json!({ "role": "user", "content": "x" }); MAX_MESSAGES + 1] });
        assert_eq!(rewrite(&many), Err(Refused::TooManyMessages));
        let long = json!({ "messages": [{ "role": "user", "content": "x".repeat(MAX_TEXT + 1) }] });
        assert_eq!(rewrite(&long), Err(Refused::TooLong));
        assert_eq!(rewrite(&ok(json!({ "max_tokens": 0 }))), Err(Refused::BadNumber("max_tokens")));
        assert_eq!(rewrite(&ok(json!({ "max_tokens": 1e12 }))), Err(Refused::BadNumber("max_tokens")));
        assert_eq!(rewrite(&ok(json!({ "temperature": "hot" }))), Err(Refused::BadNumber("temperature")));
        assert_eq!(rewrite(&ok(json!({ "max_tokens": 64 }))).unwrap()["max_tokens"], 64);
    }
}
