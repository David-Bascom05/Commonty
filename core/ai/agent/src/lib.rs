//! The agent loop (docs/design/ai.md, Agent). The model proposes tool calls;
//! every call is judged by the rules at the agent's edge, before anything
//! runs: denied calls never run and the model is told so, asked calls wait
//! for the member (or, unattended, are queued and the loop pauses), allowed
//! calls run. Tool results go back to the model as data.
pub mod asks;
pub mod command;
pub mod filetools;
#[cfg(target_os = "linux")]
pub mod files;
pub mod folder;
pub mod host;
pub mod net;
pub mod nettool;
pub mod runtool;
pub mod seatbelt;
// Linux's: namespaces, Landlock and a seccomp filter; the other systems' come when they are built and tested
#[cfg(target_os = "linux")]
pub mod sandbox;
pub mod toolbox;
use commonty_ai::rules::{check, Decision, Mode, Request, Rules};
use commonty_ai::runtime::backend::{Message, Part, Role, Tool, ToolCall};

/// What one model turn gave: its words and the calls it wants made
pub struct Turn {
    pub text: String,
    pub calls: Vec<ToolCall>,
}

/// The model, however it is reached (commonty_ai::engine::answer)
pub trait Model {
    fn turn(&mut self, messages: &[Message], tools: &[Tool]) -> Result<Turn, String>;
}

/// The tools of a session
pub trait Tools {
    fn specs(&self) -> Vec<Tool>;
    /// What the rules judge for this call; an error is a call the tool cannot read
    fn request(&self, call: &ToolCall) -> Result<Request, String>;
    /// Does it touch only the session's folder (a local read or edit)
    fn in_folder(&self, call: &ToolCall) -> bool;
    fn run(&mut self, call: &ToolCall) -> Result<String, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// nobody is there: keep the ask for later and pause the session
    Later,
}

pub struct Session<'a> {
    pub mode: Mode,
    pub member: &'a Rules,
    pub program: Option<&'a Rules>,
    pub max_turns: usize,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// the model gave a final answer
    Done(String),
    /// a call waits for a member who was not there; resume with the same messages
    Paused { call: ToolCall },
    TurnLimit,
    Failed(String),
}

fn say(role: Role, text: &str) -> Message {
    Message { role, parts: vec![Part::Text { text: text.into() }], tool_calls: vec![], tool_call_id: None }
}

fn result(call: &ToolCall, text: &str) -> Message {
    Message { tool_call_id: Some(call.id.clone()), ..say(Role::Tool, text) }
}

/// Calls of the last assistant message that have no result yet
fn pending(messages: &[Message]) -> Vec<ToolCall> {
    let Some(at) = messages.iter().rposition(|m| m.role == Role::Assistant) else { return vec![] };
    let done: Vec<&str> = messages[at + 1..].iter().filter_map(|m| m.tool_call_id.as_deref()).collect();
    messages[at].tool_calls.iter().filter(|c| !done.contains(&c.id.as_str())).cloned().collect()
}

/// Judge and run the calls that wait; a call the member is not there to
/// answer pauses the session
fn settle(s: &Session<'_>, tools: &mut dyn Tools, messages: &mut Vec<Message>, ask: &mut dyn FnMut(&ToolCall) -> Answer) -> Option<Outcome> {
    for call in pending(messages) {
        let text = match tools.request(&call) {
            Err(e) => format!("refused: {e}"),
            Ok(req) => match check(s.mode, s.member, s.program, &req, tools.in_folder(&call)) {
                Decision::Deny => "refused: the member's rules do not allow this".to_string(),
                Decision::Allow => run_one(tools, &call),
                Decision::Ask => match ask(&call) {
                    Answer::Yes => run_one(tools, &call),
                    Answer::No => "refused: the member said no".to_string(),
                    Answer::Later => return Some(Outcome::Paused { call }),
                },
            },
        };
        messages.push(result(&call, &text));
    }
    None
}

/// Run until the model answers without calls, a call must wait, or the turn
/// limit. Called again with the same messages, a paused session settles its
/// waiting calls first.
pub fn run(s: &Session<'_>, model: &mut dyn Model, tools: &mut dyn Tools, messages: &mut Vec<Message>, ask: &mut dyn FnMut(&ToolCall) -> Answer) -> Outcome {
    let specs = tools.specs();
    if let Some(o) = settle(s, tools, messages, ask) {
        return o;
    }
    for _ in 0..s.max_turns {
        let turn = match model.turn(messages, &specs) {
            Ok(t) => t,
            Err(e) => return Outcome::Failed(e),
        };
        let mut said = say(Role::Assistant, &turn.text);
        said.tool_calls = turn.calls.clone();
        messages.push(said);
        if turn.calls.is_empty() {
            return Outcome::Done(turn.text);
        }
        if let Some(o) = settle(s, tools, messages, ask) {
            return o;
        }
    }
    Outcome::TurnLimit
}

fn run_one(tools: &mut dyn Tools, call: &ToolCall) -> String {
    match tools.run(call) {
        Ok(t) => t,
        Err(e) => format!("failed: {e}"),
    }
}

#[cfg(test)]
mod tests;
