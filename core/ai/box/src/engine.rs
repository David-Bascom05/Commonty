//! The engine behind the front (docs/design/ai.md, Box inference service):
//! the box's one llama-server, reached over its unix socket. The front has
//! already made the request into the fixed shape and named the slot; this
//! sends it on and turns the model's stream into the lines the device reads.
use crate::serve::Engine;
use crate::queue::Start;
use commonty_ai::llama;
use commonty_ai::runtime::backend::{Event, Flow};
use serde_json::{json, Value};
use std::path::PathBuf;

pub struct LlamaEngine {
    pub socket: PathBuf,
}

impl Engine for LlamaEngine {
    #[cfg(unix)]
    fn run(&self, _: &Start, body: &Value, emit: &mut dyn FnMut(Value)) -> u32 {
        let result = llama::chat(&self.socket, body, &mut |e| {
            if let Event::Text { text } = e {
                emit(json!({ "type": "text", "text": text }));
            }
            Flow::Go
        });
        match result {
            Ok(done) => {
                emit(json!({ "type": "usage", "prompt": done.usage.prompt, "output": done.usage.output }));
                done.usage.output
            }
            Err(e) => {
                emit(json!({ "type": "error", "error": e.to_string() }));
                0
            }
        }
    }

    #[cfg(not(unix))]
    fn run(&self, _: &Start, _: &Value, emit: &mut dyn FnMut(Value)) -> u32 {
        emit(json!({ "type": "error", "error": "the model's socket is not available here" }));
        0
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};

    /// A llama-server stand-in: answers one chat with a stream, and keeps the body it was sent
    fn fake(path: &std::path::Path, reply: &'static str) -> Arc<Mutex<Option<Value>>> {
        let _ = std::fs::remove_file(path);
        let l = UnixListener::bind(path).unwrap();
        let seen = Arc::new(Mutex::new(None));
        let keep = seen.clone();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if line.trim_end().is_empty() {
                    break;
                }
            }
            let mut b = vec![0u8; len];
            r.read_exact(&mut b).unwrap();
            *keep.lock().unwrap() = serde_json::from_slice(&b).ok();
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/event-stream\r\n\r\n{}", reply.len(), reply).unwrap();
        });
        seen
    }

    fn start() -> Start {
        Start { id: 1, slot: 1, clear: false }
    }

    #[test]
    fn the_models_stream_becomes_the_lines_and_the_output_count() {
        let path = std::env::temp_dir().join(format!("commonty-llama-{}.sock", std::process::id()));
        let seen = fake(
            &path,
            "data: {\"id\":\"a\",\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"id\":\"a\",\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: {\"id\":\"a\",\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n",
        );
        let mut lines = vec![];
        let n = LlamaEngine { socket: path }.run(&start(), &json!({ "model": "model", "messages": [{ "role": "user", "content": "hi" }], "id_slot": 1, "cache_prompt": true }), &mut |v| lines.push(v));
        assert_eq!(n, 2);
        let texts: String = lines.iter().filter(|l| l["type"] == "text").map(|l| l["text"].as_str().unwrap()).collect();
        assert_eq!(texts, "Hello");
        assert_eq!(lines.last().unwrap(), &json!({ "type": "usage", "prompt": 3, "output": 2 }));
        let sent = seen.lock().unwrap().clone().unwrap();
        assert_eq!((sent["id_slot"].clone(), sent["stream"].clone()), (json!(1), json!(true)));
    }

    #[test]
    fn a_model_that_is_not_there_is_an_error_line_and_no_tokens() {
        let mut lines = vec![];
        let n = LlamaEngine { socket: "/nonexistent/llama.sock".into() }.run(&start(), &json!({ "messages": [] }), &mut |v| lines.push(v));
        assert_eq!(n, 0);
        assert_eq!(lines[0]["type"], "error");
    }
}
