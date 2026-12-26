//! What a device asks a box, checked field by field: only what is named here
//! reaches the model, and what is out of bounds is refused.
use commonty_ai_runtime::backend::{Job, Limits, Message, Role};
use serde::Deserialize;

/// The longest ask, a long chat with its answers
pub const MOST: u64 = 2 << 20;
const MOST_MESSAGES: usize = 512;
const MOST_OUTPUT: u32 = 16_000;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Who {
    System,
    User,
    Assistant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    role: Who,
    text: String,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
enum Wire {
    Answer { messages: Vec<Said>, most: Option<u32>, #[serde(default)] keep: bool },
}

/// The job of a `{"do":"answer","messages":[{"role","text"}],"most":n,"keep":true}`: kept, the
/// chat's next message is read on from this one
pub fn job(ask: &[u8], temperature: f32, top_p: f32) -> Result<Job, &'static str> {
    if ask.len() as u64 > MOST {
        return Err("the chat is too long");
    }
    let Wire::Answer { messages, most, keep } = serde_json::from_slice(ask).map_err(|_| "not something a box is asked")?;
    if messages.is_empty() || messages.len() > MOST_MESSAGES {
        return Err("the chat is too long, or empty");
    }
    let messages = messages
        .into_iter()
        .map(|m| Message::text(match m.role { Who::System => Role::System, Who::User => Role::User, Who::Assistant => Role::Assistant }, &m.text))
        .collect();
    let max_output = most.unwrap_or(MOST_OUTPUT).clamp(1, MOST_OUTPUT);
    Ok(Job::Generate { messages, tools: vec![], limits: Limits { max_output, temperature: Some(temperature), top_p: Some(top_p), seed: None }, slot: keep.then_some(0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_chat_in_its_bounds_reaches_the_model() {
        let good = br#"{"do":"answer","messages":[{"role":"system","text":"s"},{"role":"user","text":"hi"}],"most":99999}"#;
        let Ok(Job::Generate { messages, limits, .. }) = job(good, 0.5, 0.9) else { panic!() };
        assert_eq!((messages.len(), limits.max_output, limits.temperature), (2, MOST_OUTPUT, Some(0.5)));
        for bad in [
            r#"{"do":"answer","messages":[]}"#,
            r#"{"do":"answer","messages":[{"role":"tool","text":"x"}]}"#,
            r#"{"do":"answer","messages":[{"role":"user","text":"x","image":"y"}]}"#,
            r#"{"do":"answer","messages":[{"role":"user","text":"x"}],"slot":3}"#,
            r#"{"do":"remove"}"#,
            "nope",
        ] {
            assert!(job(bad.as_bytes(), 0.0, 1.0).is_err(), "{bad}");
        }
        let many = format!(r#"{{"do":"answer","messages":[{}]}}"#, vec![r#"{"role":"user","text":"x"}"#; MOST_MESSAGES + 1].join(","));
        assert!(job(many.as_bytes(), 0.0, 1.0).is_err());
        assert!(job(&vec![b' '; MOST as usize + 1], 0.0, 1.0).is_err());
    }
}
