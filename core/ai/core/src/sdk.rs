//! The requests of the `ai` service on the agent socket (docs/design/ai.md,
//! Commonty SDK), as one typed set the service and both SDK packages share.
//! A request is parsed from the program's JSON and bounded before anything
//! acts on it: unknown fields refused, sizes held, services named from the
//! known ones. `ai.session.answer` is not here and is refused by name: asks
//! are answered only in the app's own window, so a program cannot approve
//! its own session.
use crate::rules::Mode;
use crate::runtime::backend::{Message, Tool};
use crate::route::SERVICES;
use serde::Deserialize;

pub const MOST_MESSAGES: usize = 256;
pub const MOST_TEXT: usize = 1 << 20;
pub const MOST_TEXTS: usize = 256;
pub const MOST_SEARCH: usize = 20;
pub const MOST_TOOLS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Where {
    Local,
    Cloud,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", deny_unknown_fields)]
pub enum Request {
    #[serde(rename = "ai.models")]
    Models {
        #[serde(default)]
        task: Option<String>,
    },
    #[serde(rename = "ai.chat")]
    Chat {
        messages: Vec<Message>,
        #[serde(default)]
        task: Option<String>,
        #[serde(default)]
        route: Option<String>,
        #[serde(default)]
        tools: Vec<Tool>,
        #[serde(default)]
        stream: bool,
    },
    #[serde(rename = "ai.embed")]
    Embed { texts: Vec<String> },
    #[serde(rename = "ai.context.search")]
    ContextSearch {
        query: String,
        #[serde(default)]
        services: Vec<String>,
        #[serde(default = "eight")]
        limit: usize,
    },
    #[serde(rename = "ai.session.start")]
    SessionStart {
        #[serde(rename = "where")]
        where_: Where,
        #[serde(default)]
        folder: Option<String>,
        #[serde(default)]
        repo: Option<String>,
        /// the model: a provider key and its model as "<key id>:<model>"
        #[serde(default)]
        route: Option<String>,
        mode: Mode,
    },
    #[serde(rename = "ai.session.send")]
    SessionSend { session: String, message: String },
    /// `from`: the client's own place in the session's events (many clients read one session); none:
    /// where the last read of this program left off
    #[serde(rename = "ai.session.events")]
    SessionEvents {
        session: String,
        #[serde(default)]
        from: Option<usize>,
    },
    #[serde(rename = "ai.session.stop")]
    SessionStop { session: String },
    #[serde(rename = "ai.provenance")]
    Provenance { answer: String },
}

fn eight() -> usize {
    8
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotJson,
    NotAnAiRequest,
    /// asks are answered in the app's own window
    AnswersAreTheAppsOwn,
    Bounds(&'static str),
}

fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn parse(bytes: &[u8]) -> Result<Request, Refused> {
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Refused::NotJson)?;
    match raw["do"].as_str() {
        Some("ai.session.answer") => return Err(Refused::AnswersAreTheAppsOwn),
        Some(d) if d.starts_with("ai.") => {}
        _ => return Err(Refused::NotAnAiRequest),
    }
    let r: Request = serde_json::from_value(raw).map_err(|_| Refused::NotAnAiRequest)?;
    match &r {
        Request::Chat { messages, tools, .. } => {
            if messages.is_empty() || messages.len() > MOST_MESSAGES {
                return Err(Refused::Bounds("messages"));
            }
            if tools.len() > MOST_TOOLS {
                return Err(Refused::Bounds("tools"));
            }
            let text: usize = messages.iter().flat_map(|m| m.parts.iter()).map(|p| match p {
                crate::runtime::backend::Part::Text { text } => text.len(),
                crate::runtime::backend::Part::Image { data, .. } => data.len(),
            }).sum();
            if text > MOST_TEXT * 8 {
                return Err(Refused::Bounds("text"));
            }
        }
        Request::Embed { texts } => {
            if texts.is_empty() || texts.len() > MOST_TEXTS || texts.iter().map(String::len).sum::<usize>() > MOST_TEXT {
                return Err(Refused::Bounds("texts"));
            }
        }
        Request::ContextSearch { query, services, limit } => {
            if query.is_empty() || query.len() > 4096 || *limit == 0 || *limit > MOST_SEARCH {
                return Err(Refused::Bounds("search"));
            }
            if services.iter().any(|s| !SERVICES.contains(&s.as_str())) {
                return Err(Refused::Bounds("services"));
            }
        }
        Request::SessionStart { folder, repo, route, .. } => {
            if folder.as_deref().is_some_and(|f| f.is_empty() || f.len() > 4096 || f.contains('\0')) || repo.as_deref().is_some_and(|r| r.len() > 200) || route.as_deref().is_some_and(|r| r.len() > 300) {
                return Err(Refused::Bounds("session"));
            }
        }
        Request::SessionSend { session, message } => {
            if !id_ok(session) || message.is_empty() || message.len() > MOST_TEXT {
                return Err(Refused::Bounds("message"));
            }
        }
        Request::SessionEvents { session, .. } | Request::SessionStop { session } => {
            if !id_ok(session) {
                return Err(Refused::Bounds("session"));
            }
        }
        Request::Provenance { answer } => {
            if !id_ok(answer) {
                return Err(Refused::Bounds("answer"));
            }
        }
        Request::Models { .. } => {}
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Request, Refused> {
        parse(s.as_bytes())
    }

    #[test]
    fn a_program_cannot_answer_its_own_sessions_asks() {
        assert_eq!(p(r#"{"do":"ai.session.answer","session":"s1","ask":"a1","allow":true}"#).err(), Some(Refused::AnswersAreTheAppsOwn));
    }

    #[test]
    fn the_design_s_calls_parse_and_unknown_things_do_not() {
        assert!(matches!(p(r#"{"do":"ai.models"}"#), Ok(Request::Models { task: None })));
        assert!(matches!(p(r#"{"do":"ai.chat","messages":[{"role":"user","parts":[{"type":"text","text":"hi"}]}],"stream":true}"#), Ok(Request::Chat { .. })));
        assert!(matches!(p(r#"{"do":"ai.session.start","where":"local","folder":"/home/x/p","mode":"ask"}"#), Ok(Request::SessionStart { .. })));
        assert_eq!(p(r#"{"do":"ai.models","extra":1}"#).err(), Some(Refused::NotAnAiRequest));
        // a client's own place in a session's events: taken, and none when it has none
        assert!(matches!(p(r#"{"do":"ai.session.events","session":"s1","from":7}"#), Ok(Request::SessionEvents { from: Some(7), .. })));
        assert!(matches!(p(r#"{"do":"ai.session.events","session":"s1"}"#), Ok(Request::SessionEvents { from: None, .. })));
        assert!(p(r#"{"do":"ai.session.events","session":"s1","from":-1}"#).is_err());
        assert_eq!(p(r#"{"do":"git.list"}"#).err(), Some(Refused::NotAnAiRequest));
        assert_eq!(p("nope").err(), Some(Refused::NotJson));
    }

    #[test]
    fn sizes_and_services_are_held() {
        assert_eq!(p(r#"{"do":"ai.chat","messages":[]}"#).err(), Some(Refused::Bounds("messages")));
        assert_eq!(p(r#"{"do":"ai.embed","texts":[]}"#).err(), Some(Refused::Bounds("texts")));
        assert_eq!(p(r#"{"do":"ai.context.search","query":"x","limit":500}"#).err(), Some(Refused::Bounds("search")));
        assert_eq!(p(r#"{"do":"ai.context.search","query":"x","services":["passwords"]}"#).err(), Some(Refused::Bounds("services")));
        assert!(p(r#"{"do":"ai.context.search","query":"x","services":["mail"],"limit":5}"#).is_ok());
        assert_eq!(p(r#"{"do":"ai.session.stop","session":"../x"}"#).err(), Some(Refused::Bounds("session")));
        assert_eq!(p(r#"{"do":"ai.session.send","session":"s1","message":""}"#).err(), Some(Refused::Bounds("message")));
    }
}
