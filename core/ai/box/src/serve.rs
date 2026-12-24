//! The box's front over the transport (docs/design/ai.md, Box inference
//! service): protocol `commonty/ai-box/1`. A device opens a stream and sends
//! a token and a request, each as a four-byte length and its bytes; the box
//! answers with lines of JSON in the same framing, the last one of type
//! `done` or `error`. The token decides the class (the transport has already
//! checked the key against the signed records), the front (`front`) checks
//! and queues the request, an engine runs it in its slot, and nothing of it
//! is kept: the body is dropped when it finishes.
use crate::front::{Front, Refusal};
use crate::queue::Start;
use commonty_ai::allowance::Class;
use commonty_transport::{Conn, Peer, Transport};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

pub const ALPN: &[u8] = b"commonty/ai-box/1";
const MOST_TOKEN: usize = 4096;
const MOST_REQUEST: usize = 2 << 20;

/// Checks a one-time token (the reuse batch is the box's own) and says what class it is
pub trait Tokens: Send + Sync + 'static {
    fn class(&self, token: &[u8], peer: &Peer) -> Option<Class>;
}

/// Runs one request in its slot; blocking. Each line it emits goes to the
/// device as it comes. Returns the output tokens it served
pub trait Engine: Send + Sync + 'static {
    fn run(&self, start: &Start, body: &Value, emit: &mut dyn FnMut(Value)) -> u32;
}

/// Seconds and the hour of day on the box
pub type Clock = fn() -> (u64, u32);

struct Inner {
    front: Front,
    waiting: HashMap<u64, oneshot::Sender<(Start, Value)>>,
}

pub struct Service {
    inner: Mutex<Inner>,
    tokens: Arc<dyn Tokens>,
    engine: Arc<dyn Engine>,
    clock: Clock,
}

impl Service {
    pub fn new(front: Front, tokens: Arc<dyn Tokens>, engine: Arc<dyn Engine>, clock: Clock) -> Arc<Service> {
        Arc::new(Service { inner: Mutex::new(Inner { front, waiting: HashMap::new() }), tokens, engine, clock })
    }

    /// Start what may start now: each waiting request whose turn it is
    fn pump(&self) {
        let (_, hour) = (self.clock)();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        while let Some((start, body)) = g.front.start(hour) {
            match g.waiting.remove(&start.id) {
                Some(tx) => {
                    if let Err((s, _)) = tx.send((start, body)) {
                        // the device went away while it waited
                        g.front.finish(s.id, 0);
                    }
                }
                None => g.front.finish(start.id, 0),
            }
        }
    }

    fn intake(&self, class: Class, wire: &[u8]) -> Result<(u64, oneshot::Receiver<(Start, Value)>), Refusal> {
        let (now, hour) = (self.clock)();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = g.front.intake(class, wire, now, hour)?;
        let (tx, rx) = oneshot::channel();
        g.waiting.insert(id, tx);
        Ok((id, rx))
    }

    fn finish(&self, id: u64, output: u32) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).front.finish(id, output);
        self.pump();
    }

    /// Bodies the front holds: what waits or runs, never more
    pub fn held(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).front.held()
    }
}

async fn frame<R: tokio::io::AsyncRead + Unpin>(r: &mut R, most: usize) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await.ok()?;
    let n = u32::from_be_bytes(len) as usize;
    if n > most {
        return None;
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b).await.ok()?;
    Some(b)
}

/// One frame: its length, then its bytes
pub fn framed(v: &Value) -> Vec<u8> {
    let b = v.to_string().into_bytes();
    let mut out = (b.len() as u32).to_be_bytes().to_vec();
    out.extend(b);
    out
}

async fn stream(svc: Arc<Service>, peer: Peer, mut s: commonty_transport::Stream) {
    let (Some(token), Some(wire)) = (frame(&mut s.recv, MOST_TOKEN).await, frame(&mut s.recv, MOST_REQUEST).await) else { return };
    let fail = |why: &str| framed(&json!({ "type": "error", "error": why }));
    let Some(class) = svc.tokens.class(&token, &peer) else {
        let _ = s.send.write_all(&fail("refused")).await;
        let _ = s.send.shutdown().await;
        return;
    };
    let (id, rx) = match svc.intake(class, &wire) {
        Ok(x) => x,
        Err(r) => {
            let _ = s.send.write_all(&fail(&format!("{r:?}"))).await;
            let _ = s.send.shutdown().await;
            return;
        }
    };
    svc.pump();
    let Ok((start, body)) = rx.await else { return };
    let (tx, mut lines) = mpsc::unbounded_channel::<Value>();
    let engine = svc.engine.clone();
    let run = tokio::task::spawn_blocking(move || engine.run(&start, &body, &mut |v| drop(tx.send(v))));
    while let Some(v) = lines.recv().await {
        if s.send.write_all(&framed(&v)).await.is_err() {
            break;
        }
    }
    let output = run.await.unwrap_or(0);
    svc.finish(id, output);
    let _ = s.send.write_all(&framed(&json!({ "type": "done" }))).await;
    let _ = s.send.shutdown().await;
}

async fn connection(svc: Arc<Service>, conn: Conn) {
    if conn.alpn() != ALPN {
        conn.close("not this protocol");
        return;
    }
    let peer = conn.peer().clone();
    while let Ok(s) = conn.accept().await {
        tokio::spawn(stream(svc.clone(), peer.clone(), s));
    }
}

/// Serve until the transport closes
pub async fn serve(svc: Arc<Service>, transport: Arc<dyn Transport>) {
    while let Some(conn) = transport.accept().await {
        tokio::spawn(connection(svc.clone(), conn));
    }
}

/// The device's side: ask a box once, and every line it answers with
pub async fn ask(conn: &Conn, token: &[u8], wire: &Value) -> Result<Vec<Value>, String> {
    let mut s = conn.open().await.map_err(|e| e.to_string())?;
    let w = wire.to_string().into_bytes();
    let mut out = (token.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(token);
    out.extend((w.len() as u32).to_be_bytes());
    out.extend(w);
    s.send.write_all(&out).await.map_err(|e| e.to_string())?;
    s.send.shutdown().await.map_err(|e| e.to_string())?;
    let mut lines = vec![];
    while let Some(b) = frame(&mut s.recv, 8 << 20).await {
        let v: Value = serde_json::from_slice(&b).map_err(|_| "the box answered with something that is not JSON")?;
        let end = matches!(v["type"].as_str(), Some("done") | Some("error"));
        lines.push(v);
        if end {
            break;
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{Cap, Limits, Queue};
    use commonty_transport::mem::Hub;
    use commonty_transport::{Kind, NodeAddr, NodeKey, Roster};

    struct Fixed;
    impl Tokens for Fixed {
        fn class(&self, token: &[u8], _: &Peer) -> Option<Class> {
            match token {
                b"owner" => Some(Class::Owner),
                b"base" => Some(Class::Base),
                _ => None,
            }
        }
    }

    struct Echo;
    impl Engine for Echo {
        fn run(&self, start: &Start, body: &Value, emit: &mut dyn FnMut(Value)) -> u32 {
            let said = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
            emit(json!({ "type": "text", "text": said, "slot": start.slot }));
            emit(json!({ "type": "text", "text": "!" }));
            2
        }
    }

    fn clock() -> (u64, u32) {
        (1_800_000_000, 12)
    }

    async fn rig() -> (Arc<Service>, Conn) {
        let hub = Hub::new();
        let roster = Roster::new();
        let (a, b) = (NodeKey([1; 32]), NodeKey([2; 32]));
        roster.set(a, Peer { kind: Kind::Device, name: "laptop".into(), owner: "alice".into() });
        roster.set(b, Peer { kind: Kind::Box, name: "box".into(), owner: "alice".into() });
        let device = hub.node(a, roster.clone(), vec![ALPN.to_vec(), b"other".to_vec()]);
        let boxed = hub.node(b, roster, vec![ALPN.to_vec(), b"other".to_vec()]);
        let svc = Service::new(Front::new(Queue::new(2, Limits::default(), Cap::All)), Arc::new(Fixed), Arc::new(Echo), clock);
        tokio::spawn(serve(svc.clone(), boxed));
        let conn = device.dial(&NodeAddr { key: b, direct: vec![], relays: vec![] }, ALPN).await.unwrap();
        (svc, conn)
    }

    fn wire(text: &str) -> Value {
        json!({ "session": "00112233445566778899aabbccddeeff", "request": { "messages": [{ "role": "user", "content": text }] } })
    }

    #[tokio::test]
    async fn a_request_with_a_good_token_is_answered_line_by_line_and_nothing_is_kept() {
        let (svc, conn) = rig().await;
        let lines = ask(&conn, b"owner", &wire("hi")).await.unwrap();
        let types: Vec<_> = lines.iter().map(|l| l["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["text", "text", "done"]);
        assert_eq!(lines[0]["text"], "hi");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(svc.held(), 0, "the body is gone when the answer is");
    }

    #[tokio::test]
    async fn a_token_the_box_does_not_know_and_a_bad_request_are_refused_and_leave_nothing() {
        let (svc, conn) = rig().await;
        let l = ask(&conn, b"forged", &wire("hi")).await.unwrap();
        assert_eq!((l.len(), l[0]["type"].as_str(), l[0]["error"].as_str()), (1, Some("error"), Some("refused")));
        let bad = json!({ "session": "00112233445566778899aabbccddeeff", "request": { "messages": [], "slot": 3 } });
        let l = ask(&conn, b"owner", &bad).await.unwrap();
        assert_eq!(l[0]["type"], "error");
        let extra = json!({ "session": "00112233445566778899aabbccddeeff", "class": "owner", "request": { "messages": [{ "role": "user", "content": "x" }] } });
        assert_eq!(ask(&conn, b"base", &extra).await.unwrap()[0]["type"], "error");
        assert_eq!(svc.held(), 0);
    }

    #[tokio::test]
    async fn several_at_once_each_get_their_own_answer() {
        let (_svc, conn) = rig().await;
        let conn = Arc::new(conn);
        let mut tasks = vec![];
        for i in 0..6 {
            let c = conn.clone();
            tasks.push(tokio::spawn(async move {
                let w = json!({ "session": format!("{:032x}", i + 1), "request": { "messages": [{ "role": "user", "content": format!("m{i}") }] } });
                (i, ask(&c, b"owner", &w).await.unwrap())
            }));
        }
        for t in tasks {
            let (i, lines) = t.await.unwrap();
            assert_eq!(lines[0]["text"], format!("m{i}"));
            assert_eq!(lines.last().unwrap()["type"], "done");
        }
    }
}
