//! Agent sessions (docs/design/ai.md, Agent): each one a thread that runs the
//! loop (`run`) over its own folder's tools, the rules judging every call. A
//! program starts one, sends it messages and reads its events; a call that
//! must ask the member is queued as an ask and the session pauses: only the
//! app's own window answers it (`answer`, never offered to a program).
//! Events are those of the work done since the last message, once it is done.
use crate::asks::{notification, Asks};
use crate::{run, Answer, Model, Outcome, Session, Tools};
use commonty_ai::rules::{Mode, Rules};
use commonty_ai::runtime::backend::{Message, Part, Role, ToolCall};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Condvar, Mutex};

pub const MOST_SESSIONS: usize = 8;

/// What a session is made of: its model and its tools
pub struct Made {
    pub model: Box<dyn Model + Send>,
    pub tools: Box<dyn Tools + Send>,
    pub member: Rules,
    pub program: Option<Rules>,
    pub mode: Mode,
    pub max_turns: usize,
}

struct Shared {
    events: Mutex<Vec<Value>>,
    more: Condvar,
}

impl Shared {
    fn push(&self, v: Value) {
        self.events.lock().unwrap_or_else(|e| e.into_inner()).push(v);
        self.more.notify_all();
    }
}

enum Command {
    Send(String),
    /// the member's answer to the ask that paused the session
    Answer(Answer),
    Stop,
}

struct Live {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    asks: Arc<Mutex<Asks>>,
}

#[derive(Default)]
pub struct Host {
    sessions: Mutex<HashMap<String, Live>>,
    next: Mutex<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    TooMany,
    NoSuchSession,
    NoSuchAsk,
    /// the work could not be begun (the device is locked)
    Locked,
}

fn text_of(m: &Message) -> String {
    m.parts.iter().map(|p| match p { Part::Text { text } => text.as_str(), Part::Image { .. } => "" }).collect()
}

/// The events of what a run added to the conversation
fn events_of(added: &[Message], out: &Outcome) -> Vec<Value> {
    let mut ev = vec![];
    for m in added {
        match m.role {
            Role::Assistant => {
                let t = text_of(m);
                if !t.is_empty() {
                    ev.push(json!({ "type": "text", "text": t }));
                }
                for c in &m.tool_calls {
                    ev.push(json!({ "type": "tool_call", "id": c.id, "name": c.name, "arguments": c.arguments }));
                }
            }
            Role::Tool => ev.push(json!({ "type": "tool_result", "id": m.tool_call_id, "result": text_of(m) })),
            _ => {}
        }
    }
    ev.push(match out {
        Outcome::Done(_) => json!({ "type": "done" }),
        Outcome::Paused { call } => json!({ "type": "waiting", "call": call.id }),
        Outcome::TurnLimit => json!({ "type": "error", "error": "the session ran out of turns" }),
        Outcome::Failed(e) => json!({ "type": "error", "error": e }),
    });
    ev
}

fn summary(c: &ToolCall) -> String {
    format!("{} {}", c.name, c.arguments)
}

impl Host {
    /// `spawn` starts the session's work on a thread of the caller's choosing, true when it began (the app
    /// hands it the device's `behind`, so a lock ends it)
    pub fn start(&self, made: Made, now: u64, spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> bool) -> Result<String, Refused> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if sessions.len() >= MOST_SESSIONS {
            return Err(Refused::TooMany);
        }
        let id = {
            let mut n = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            format!("s{}-{}", now, *n)
        };
        let (tx, rx) = mpsc::channel::<Command>();
        let shared = Arc::new(Shared { events: Mutex::new(vec![]), more: Condvar::new() });
        let asks = Arc::new(Mutex::new(Asks::default()));
        let (sh, ak) = (shared.clone(), asks.clone());
        let began = spawn(Box::new(move || {
            let Made { mut model, mut tools, member, program, mode, max_turns } = made;
            let mut messages: Vec<Message> = vec![];
            let mut pending: Option<String> = None;
            while let Ok(cmd) = rx.recv() {
                let mut answer = Answer::Later;
                match cmd {
                    Command::Stop => break,
                    Command::Send(text) => {
                        // a message while an ask is open waits: the member answers first
                        if pending.is_some() {
                            sh.push(json!({ "type": "error", "error": "an ask is waiting for the member" }));
                            continue;
                        }
                        messages.push(Message { role: Role::User, parts: vec![Part::Text { text }], tool_calls: vec![], tool_call_id: None });
                    }
                    Command::Answer(a) => {
                        if pending.take().is_none() {
                            continue;
                        }
                        answer = a;
                    }
                }
                let before = messages.len();
                let s = Session { mode, member: &member, program: program.as_ref(), max_turns };
                // the member's answer is for the call that asked, and no other: the next asks again
                let mut spent = false;
                let out = run(&s, &mut *model, &mut *tools, &mut messages, &mut |_| {
                    if std::mem::replace(&mut spent, true) { Answer::Later } else { answer }
                });
                for e in events_of(&messages[before..], &out) {
                    sh.push(e);
                }
                if let Outcome::Paused { call } = &out {
                    let ask = ak.lock().unwrap_or_else(|e| e.into_inner()).keep(&call.id, &summary(call), now).ok();
                    match ask {
                        Some(id) => {
                            pending = Some(id.clone());
                            sh.push(json!({ "type": "ask", "ask": id, "summary": summary(call), "notice": notification(1) }));
                        }
                        None => sh.push(json!({ "type": "error", "error": "too many asks are waiting" })),
                    }
                }
            }
            sh.push(json!({ "type": "stopped" }));
        }));
        if !began {
            return Err(Refused::Locked);
        }
        sessions.insert(id.clone(), Live { commands: tx, shared, asks });
        Ok(id)
    }

    fn live<T>(&self, id: &str, f: impl FnOnce(&Live) -> T) -> Result<T, Refused> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(f).ok_or(Refused::NoSuchSession)
    }

    pub fn send(&self, id: &str, message: &str) -> Result<(), Refused> {
        self.live(id, |l| l.commands.send(Command::Send(message.to_string())).map_err(|_| Refused::NoSuchSession))?
    }

    /// The events from `from` on, waiting up to `ms` for one
    pub fn events(&self, id: &str, from: usize, ms: u64) -> Result<Vec<Value>, Refused> {
        let shared = self.live(id, |l| l.shared.clone())?;
        let g = shared.events.lock().unwrap_or_else(|e| e.into_inner());
        let (g, _) = shared.more.wait_timeout_while(g, std::time::Duration::from_millis(ms), |e| e.len() <= from).unwrap_or_else(|e| e.into_inner());
        Ok(g.iter().skip(from).cloned().collect())
    }

    /// The member's answer, from the app's own window: bound to the session and the ask's id, once
    pub fn answer(&self, id: &str, ask: &str, a: Answer) -> Result<(), Refused> {
        self.live(id, |l| {
            let waiting = l.asks.lock().unwrap_or_else(|e| e.into_inner()).answer(ask, a).map_err(|_| Refused::NoSuchAsk)?;
            match waiting {
                Some(_) => l.commands.send(Command::Answer(a)).map_err(|_| Refused::NoSuchSession),
                // later: it stays waiting
                None => Ok(()),
            }
        })?
    }

    pub fn stop(&self, id: &str) -> Result<(), Refused> {
        let live = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(id).ok_or(Refused::NoSuchSession)?;
        let _ = live.commands.send(Command::Stop);
        Ok(())
    }

    /// Every ask waiting for the member, with its session: what the app's window shows
    pub fn waiting(&self) -> Vec<(String, String, String)> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = vec![];
        for (id, live) in sessions.iter() {
            for w in live.asks.lock().unwrap_or_else(|e| e.into_inner()).list() {
                out.push((id.clone(), w.id.clone(), w.summary.clone()));
            }
        }
        out.sort();
        out
    }

    pub fn count(&self) -> usize {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filetools::FileTools;
    use crate::folder::Folder;
    use crate::Turn;
    use commonty_ai::runtime::backend::Tool;
    use std::fs;

    struct Script(Vec<Turn>);
    impl Model for Script {
        fn turn(&mut self, _: &[Message], _: &[Tool]) -> Result<Turn, String> {
            if self.0.is_empty() { Err("out of turns".into()) } else { Ok(self.0.remove(0)) }
        }
    }
    /// the tests' own thread: the app hands the device's `behind` instead
    fn plain(f: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::spawn(f);
        true
    }
    fn call(id: &str, name: &str, args: Value) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments: args.to_string() }
    }
    fn made(dir: &std::path::Path, mode: Mode, turns: Vec<Turn>) -> Made {
        let tools = FileTools { folder: Folder::new(dir).unwrap() };
        Made { model: Box::new(Script(turns)), tools: Box::new(tools), member: Rules::default(), program: None, mode, max_turns: 6 }
    }
    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("commonty-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn until_type(h: &Host, id: &str, ty: &str) -> Vec<Value> {
        let mut all = vec![];
        for _ in 0..50 {
            all.extend(h.events(id, all.len(), 100).unwrap());
            if all.iter().any(|e| e["type"] == ty) {
                return all;
            }
        }
        panic!("no {ty} in {all:?}");
    }

    #[test]
    fn a_session_works_in_its_folder_and_tells_what_it_did() {
        let d = scratch("work");
        let h = Host::default();
        let turns = vec![
            Turn { text: String::new(), calls: vec![call("1", "Edit", json!({ "path": "n.txt", "text": "hello" }))] },
            Turn { text: "wrote it".into(), calls: vec![] },
        ];
        let id = h.start(made(&d, Mode::AcceptEdits, turns), 1, plain).unwrap();
        h.send(&id, "make a file").unwrap();
        let ev = until_type(&h, &id, "done");
        assert_eq!(fs::read_to_string(d.join("n.txt")).unwrap(), "hello");
        let types: Vec<_> = ev.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["tool_call", "tool_result", "text", "done"]);
        h.stop(&id).unwrap();
        assert_eq!(h.count(), 0);
    }

    #[test]
    fn a_call_that_asks_pauses_the_session_until_the_app_answers_it_once() {
        let d = scratch("ask");
        let h = Host::default();
        let turns = vec![
            Turn { text: String::new(), calls: vec![call("1", "Edit", json!({ "path": "a.txt", "text": "x" }))] },
            Turn { text: "done".into(), calls: vec![] },
        ];
        // Ask mode: a change is asked about
        let id = h.start(made(&d, Mode::Ask, turns), 1, plain).unwrap();
        h.send(&id, "go").unwrap();
        let ev = until_type(&h, &id, "ask");
        assert!(!d.join("a.txt").exists(), "nothing ran before the answer");
        let ask = ev.iter().find(|e| e["type"] == "ask").unwrap()["ask"].as_str().unwrap().to_string();
        assert_eq!(h.answer(&id, "ask-guessed", Answer::Yes), Err(Refused::NoSuchAsk));
        assert_eq!(h.waiting().len(), 1, "the window can list it");
        h.answer(&id, &ask, Answer::Yes).unwrap();
        let ev = until_type(&h, &id, "done");
        assert!(h.waiting().is_empty());
        assert!(ev.iter().any(|e| e["type"] == "tool_result"));
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "x");
        assert_eq!(h.answer(&id, &ask, Answer::Yes), Err(Refused::NoSuchAsk), "answered once");
        h.stop(&id).unwrap();
    }

    #[test]
    fn a_yes_is_for_the_one_call_that_asked_and_the_next_asks_again() {
        let d = scratch("two");
        let h = Host::default();
        let turns = vec![
            Turn { text: String::new(), calls: vec![call("1", "Edit", json!({ "path": "a.txt", "text": "1" })), call("2", "Edit", json!({ "path": "b.txt", "text": "2" }))] },
            Turn { text: "done".into(), calls: vec![] },
        ];
        let id = h.start(made(&d, Mode::Ask, turns), 1, plain).unwrap();
        h.send(&id, "go").unwrap();
        let first = until_type(&h, &id, "ask");
        let a1 = first.iter().find(|e| e["type"] == "ask").unwrap()["ask"].as_str().unwrap().to_string();
        h.answer(&id, &a1, Answer::Yes).unwrap();
        // it runs the first and asks about the second
        let mut seen = first.len();
        let mut a2 = None;
        for _ in 0..50 {
            let more = h.events(&id, seen, 100).unwrap();
            seen += more.len();
            if let Some(e) = more.iter().find(|e| e["type"] == "ask") {
                a2 = Some(e["ask"].as_str().unwrap().to_string());
                break;
            }
        }
        assert!(a2.is_some(), "the second call asks for itself");
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "1");
        assert!(!d.join("b.txt").exists(), "a yes to the first is not a yes to the second");
        h.stop(&id).unwrap();
    }

    #[test]
    fn a_no_refuses_the_call_and_the_session_carries_on() {
        let d = scratch("no");
        let h = Host::default();
        let turns = vec![
            Turn { text: String::new(), calls: vec![call("1", "Edit", json!({ "path": "a.txt", "text": "x" }))] },
            Turn { text: "ok, not doing that".into(), calls: vec![] },
        ];
        let id = h.start(made(&d, Mode::Ask, turns), 1, plain).unwrap();
        h.send(&id, "go").unwrap();
        let ev = until_type(&h, &id, "ask");
        let ask = ev.iter().find(|e| e["type"] == "ask").unwrap()["ask"].as_str().unwrap().to_string();
        h.answer(&id, &ask, Answer::No).unwrap();
        let ev = until_type(&h, &id, "done");
        assert!(!d.join("a.txt").exists());
        assert!(ev.iter().any(|e| e["type"] == "tool_result" && e["result"].as_str().unwrap().starts_with("refused")));
        h.stop(&id).unwrap();
    }

    #[test]
    fn sessions_are_bounded_and_an_unknown_one_is_refused() {
        let d = scratch("many");
        let h = Host::default();
        for _ in 0..MOST_SESSIONS {
            h.start(made(&d, Mode::Plan, vec![]), 1, plain).unwrap();
        }
        assert_eq!(h.start(made(&d, Mode::Plan, vec![]), 1, plain).err(), Some(Refused::TooMany));
        assert_eq!(h.send("nope", "x"), Err(Refused::NoSuchSession));
        assert_eq!(h.stop("nope"), Err(Refused::NoSuchSession));
    }
}
