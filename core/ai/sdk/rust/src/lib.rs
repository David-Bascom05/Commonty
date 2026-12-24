//! The Commonty SDK for Rust (docs/design/ai.md, Commonty SDK): the same
//! calls as the Python and JavaScript packages, over the agent socket's
//! frames (docs/design/agent.md): one byte for the kind (J, D, E), four for
//! the length, then the bytes. A connection starts with `hello`, then
//! carries requests for the `ai` service only. The program is identified by
//! the kernel and approved once in the app: there is no key. It has no call
//! to answer a session's ask: asks are answered in the app's own window.
use serde_json::{json, Value};
use std::io::{self, Read, Write};

pub const VERSION: u64 = 1;
const MOST_JSON: usize = 256 * 1024 * 64;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// the app answered with an error
    App(String),
    /// the bytes were not frames, or not what was asked
    Protocol(&'static str),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

fn put(w: &mut impl Write, kind: u8, body: &[u8]) -> io::Result<()> {
    let mut head = [0u8; 5];
    head[0] = kind;
    head[1..].copy_from_slice(&(body.len() as u32).to_be_bytes());
    w.write_all(&head)?;
    w.write_all(body)?;
    w.flush()
}

fn take(r: &mut impl Read) -> Result<(u8, Vec<u8>), Error> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if !matches!(head[0], b'J' | b'D' | b'E') || len > MOST_JSON {
        return Err(Error::Protocol("not a frame"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok((head[0], body))
}

pub struct Client<S: Read + Write> {
    stream: S,
}

#[cfg(unix)]
impl Client<std::os::unix::net::UnixStream> {
    /// Connect to the agent socket in the runtime folder
    pub fn connect() -> Result<Self, Error> {
        let run = std::env::var_os("XDG_RUNTIME_DIR").ok_or(Error::Protocol("no agent socket on this system"))?;
        let path = std::path::Path::new(&run).join("commonty").join("agent.sock");
        Client::over(std::os::unix::net::UnixStream::connect(path)?, false)
    }
}

impl<S: Read + Write> Client<S> {
    /// Say hello on an open stream
    pub fn over(stream: S, interactive: bool) -> Result<Self, Error> {
        let mut c = Client { stream };
        c.call(&json!({ "version": VERSION, "service": "ai", "interactive": interactive }))?;
        Ok(c)
    }

    fn send(&mut self, request: &Value) -> Result<(), Error> {
        put(&mut self.stream, b'J', request.to_string().as_bytes())?;
        Ok(())
    }

    fn answer(&mut self) -> Result<Value, Error> {
        let (kind, body) = take(&mut self.stream)?;
        if kind != b'J' {
            return Err(Error::Protocol("expected an answer"));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol("not JSON"))?;
        match v.get("error") {
            Some(e) if !e.is_null() => Err(Error::App(e.as_str().map_or_else(|| e.to_string(), String::from))),
            _ => Ok(v),
        }
    }

    fn call(&mut self, request: &Value) -> Result<Value, Error> {
        self.send(request)?;
        self.answer()
    }

    /// Events until the one of type `done`, handed to `each`. The app
    /// answers a streaming call with one answer naming the stream, then the
    /// events as lines of JSON in data frames up to an end frame
    fn events(&mut self, request: &Value, mut each: impl FnMut(&Value)) -> Result<(), Error> {
        self.send(request)?;
        let first = self.answer()?;
        if first["stream"] == "events" {
            let mut pending: Vec<u8> = vec![];
            loop {
                let (kind, body) = take(&mut self.stream)?;
                match kind {
                    b'E' => return Ok(()),
                    b'D' => pending.extend_from_slice(&body),
                    _ => return Err(Error::Protocol("expected events")),
                }
                while let Some(at) = pending.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = pending.drain(..=at).collect();
                    if line.len() > 1 {
                        let ev: Value = serde_json::from_slice(&line).map_err(|_| Error::Protocol("not JSON"))?;
                        each(&ev);
                        if ev["type"] == "done" {
                            return Ok(());
                        }
                    }
                }
            }
        }
        let mut ev = first;
        loop {
            each(&ev);
            if ev["type"] == "done" {
                return Ok(());
            }
            ev = self.answer()?;
        }
    }

    pub fn models(&mut self, task: Option<&str>) -> Result<Value, Error> {
        let mut r = json!({ "do": "ai.models" });
        if let Some(t) = task {
            r["task"] = json!(t);
        }
        self.call(&r)
    }

    pub fn chat(&mut self, messages: Value, each: impl FnMut(&Value)) -> Result<(), Error> {
        self.events(&json!({ "do": "ai.chat", "messages": messages, "stream": true }), each)
    }

    pub fn embed(&mut self, texts: &[&str]) -> Result<Value, Error> {
        self.call(&json!({ "do": "ai.embed", "texts": texts }))
    }

    pub fn context_search(&mut self, query: &str, services: &[&str], limit: usize) -> Result<Value, Error> {
        self.call(&json!({ "do": "ai.context.search", "query": query, "services": services, "limit": limit }))
    }

    /// Start an agent session in a folder; its id. `route` is a provider key
    /// and model, "<key id>:<model>"
    pub fn session_start(&mut self, folder: &str, mode: &str, route: Option<&str>) -> Result<String, Error> {
        let mut r = json!({ "do": "ai.session.start", "where": "local", "folder": folder, "mode": mode });
        if let Some(x) = route {
            r["route"] = json!(x);
        }
        let v = self.call(&r)?;
        v["session"].as_str().map(String::from).ok_or(Error::Protocol("no session id"))
    }

    pub fn session_send(&mut self, session: &str, message: &str) -> Result<Value, Error> {
        self.call(&json!({ "do": "ai.session.send", "session": session, "message": message }))
    }

    /// The session's events since the last call (waits up to a second for one): each has a
    /// `type` (text, tool_call, tool_result, ask, waiting, done, error). An `ask` is answered in the app, never here.
    pub fn session_events(&mut self, session: &str) -> Result<Vec<Value>, Error> {
        let v = self.call(&json!({ "do": "ai.session.events", "session": session }))?;
        Ok(v["events"].as_array().cloned().unwrap_or_default())
    }

    pub fn session_stop(&mut self, session: &str) -> Result<Value, Error> {
        self.call(&json!({ "do": "ai.session.stop", "session": session }))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::thread;

    /// A fake app: for each scripted request, the answers to send back
    fn app(script: Vec<Vec<Value>>) -> (UnixStream, thread::JoinHandle<Vec<Value>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let t = thread::spawn(move || {
            let mut s = theirs;
            let mut seen = vec![];
            for answers in script {
                let (_, body) = take(&mut s).unwrap();
                seen.push(serde_json::from_slice(&body).unwrap());
                for a in answers {
                    put(&mut s, b'J', a.to_string().as_bytes()).unwrap();
                }
            }
            seen
        });
        (ours, t)
    }

    #[test]
    fn hello_names_the_ai_service_and_chat_streams_until_done() {
        let (s, t) = app(vec![vec![json!({ "ok": true })], vec![json!({ "type": "text", "text": "Hi" }), json!({ "type": "done" })]]);
        let mut c = Client::over(s, false).unwrap();
        let mut types = vec![];
        c.chat(json!([{ "role": "user", "content": "x" }]), |e| types.push(e["type"].as_str().unwrap().to_string())).unwrap();
        assert_eq!(types, ["text", "done"]);
        let seen = t.join().unwrap();
        assert_eq!(seen[0], json!({ "version": 1, "service": "ai", "interactive": false }));
        assert_eq!(seen[1]["do"], "ai.chat");
    }

    #[test]
    fn a_streamed_chat_is_lines_in_data_frames_split_anywhere() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let t = thread::spawn(move || {
            let mut s = theirs;
            take(&mut s).unwrap();
            put(&mut s, b'J', br#"{"ok":true}"#).unwrap();
            take(&mut s).unwrap();
            put(&mut s, b'J', br#"{"ok":true,"stream":"events"}"#).unwrap();
            let lines = b"{\"type\":\"text\",\"text\":\"Hi\"}\n{\"type\":\"done\"}\n";
            put(&mut s, b'D', &lines[..9]).unwrap();
            put(&mut s, b'D', &lines[9..]).unwrap();
            put(&mut s, b'E', b"").unwrap();
        });
        let mut c = Client::over(ours, false).unwrap();
        let mut types = vec![];
        c.chat(json!([{ "role": "user", "content": "x" }]), |e| types.push(e["type"].as_str().unwrap().to_string())).unwrap();
        t.join().unwrap();
        assert_eq!(types, ["text", "done"]);
    }

    #[test]
    fn an_error_answer_is_an_error_and_bad_frames_are_refused() {
        let (s, _t) = app(vec![vec![json!({ "ok": true })], vec![json!({ "error": "not approved" })]]);
        let mut c = Client::over(s, false).unwrap();
        assert!(matches!(c.models(None), Err(Error::App(m)) if m == "not approved"));
        let (mut a, mut b) = UnixStream::pair().unwrap();
        b.write_all(&[b'X', 0, 0, 0, 0]).unwrap();
        assert!(matches!(take(&mut a), Err(Error::Protocol(_))));
        b.write_all(&[b'J', 0xff, 0xff, 0xff, 0xff]).unwrap();
        assert!(matches!(take(&mut a), Err(Error::Protocol(_))));
    }

    #[test]
    fn a_session_is_started_in_a_folder_and_written_to() {
        let (s, t) = app(vec![vec![json!({ "ok": true })], vec![json!({ "session": "s1-1" })], vec![json!({ "ok": true })]]);
        let mut c = Client::over(s, false).unwrap();
        let id = c.session_start("/home/x/p", "ask", Some("k1:m")).unwrap();
        c.session_send(&id, "go").unwrap();
        let seen = t.join().unwrap();
        assert_eq!(seen[1], json!({ "do": "ai.session.start", "where": "local", "folder": "/home/x/p", "mode": "ask", "route": "k1:m" }));
        assert_eq!(seen[2], json!({ "do": "ai.session.send", "session": "s1-1", "message": "go" }));
    }

    #[test]
    fn there_is_no_call_to_answer_a_sessions_ask() {
        // asks are answered in the app's window; the SDK offers no way to send ai.session.answer
        let src = include_str!("lib.rs");
        let code = src.split("#[cfg(all(test").next().unwrap();
        assert!(!code.contains("ai.session.answer\" "), "{code}");
        assert!(!code.contains("fn session_answer"));
    }
}
