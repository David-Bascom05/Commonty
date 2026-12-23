//! The notifications hub (passwords.md, Push and live changes): SignalR
//! over a WebSocket, as Bitwarden's server speaks it to the browser
//! extensions and the desktop app. Checked against the pinned clients: no
//! negotiate (they connect with skipNegotiation), MessagePack, a JSON
//! handshake, `ReceiveMessage` invocations carrying `{Type, Payload,
//! ContextId}`. The command line client and the Android app have no hub

use commonty_loopback::http::{Request, Response};
use commonty_loopback::server::Duplex;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Bitwarden's notification types (checked in the pinned clients)
pub mod kind {
    pub const CIPHER_UPDATE: i64 = 0;
    pub const CIPHER_CREATE: i64 = 1;
    pub const FOLDER_DELETE: i64 = 3;
    pub const VAULT: i64 = 5;
    pub const FOLDER_CREATE: i64 = 7;
    pub const FOLDER_UPDATE: i64 = 8;
    pub const CIPHER_DELETE: i64 = 9;
    pub const LOG_OUT: i64 = 11;
}

/// A ping at least this often: the clients give up after 30 s without one
const PING: Duration = Duration::from_secs(10);

/// A MessagePack value, as much as the hub sends
#[derive(Debug, Clone, PartialEq)]
pub enum Pack {
    Nil,
    Bool(bool),
    Int(i64),
    Str(String),
    /// a MessagePack timestamp (extension -1), seconds and nanoseconds
    Time(i64, u32),
    Array(Vec<Pack>),
    Map(Vec<(String, Pack)>),
}

fn len_head(out: &mut Vec<u8>, n: usize, fix: u8, fix_max: usize, b16: u8, b32: u8) {
    if n <= fix_max {
        out.push(fix | n as u8);
    } else if n <= u16::MAX as usize {
        out.push(b16);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(b32);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    }
}

impl Pack {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Pack::Nil => out.push(0xc0),
            Pack::Bool(b) => out.push(if *b { 0xc3 } else { 0xc2 }),
            Pack::Int(n) => {
                let n = *n;
                if (0..=0x7f).contains(&n) {
                    out.push(n as u8);
                } else if (-32..0).contains(&n) {
                    out.push(n as i8 as u8);
                } else {
                    out.push(0xd3);
                    out.extend_from_slice(&n.to_be_bytes());
                }
            }
            Pack::Str(s) => {
                let b = s.as_bytes();
                if b.len() <= 31 {
                    out.push(0xa0 | b.len() as u8);
                } else if b.len() <= 0xff {
                    out.push(0xd9);
                    out.push(b.len() as u8);
                } else {
                    len_head(out, b.len(), 0, 0, 0xda, 0xdb);
                }
                out.extend_from_slice(b);
            }
            Pack::Time(secs, nanos) => {
                // timestamp 96: fixed 12 bytes, any seconds
                out.extend_from_slice(&[0xc7, 12, 0xff]);
                out.extend_from_slice(&nanos.to_be_bytes());
                out.extend_from_slice(&secs.to_be_bytes());
            }
            Pack::Array(a) => {
                len_head(out, a.len(), 0x90, 15, 0xdc, 0xdd);
                for x in a {
                    x.encode(out);
                }
            }
            Pack::Map(m) => {
                len_head(out, m.len(), 0x80, 15, 0xde, 0xdf);
                for (k, v) in m {
                    Pack::Str(k.clone()).encode(out);
                    v.encode(out);
                }
            }
        }
    }
}

/// One SignalR binary message: its length as a 7-bit varint, then the body
pub fn frame(msg: &Pack) -> Vec<u8> {
    let mut body = Vec::new();
    msg.encode(&mut body);
    let mut out = Vec::new();
    let mut n = body.len();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
    out.extend_from_slice(&body);
    out
}

fn now_time() -> Pack {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Pack::Time(d.as_secs() as i64, d.subsec_nanos())
}

/// `ReceiveMessage` with one Bitwarden notification
pub fn notification(kind: i64, payload: Vec<(String, Pack)>, context: Option<&str>) -> Vec<u8> {
    frame(&Pack::Array(vec![
        Pack::Int(1),
        Pack::Map(vec![]),
        Pack::Nil,
        Pack::Str("ReceiveMessage".into()),
        Pack::Array(vec![Pack::Map(vec![
            ("Type".into(), Pack::Int(kind)),
            ("Payload".into(), Pack::Map(payload)),
            ("ContextId".into(), context.map(|c| Pack::Str(c.into())).unwrap_or(Pack::Nil)),
        ])]),
    ]))
}

struct Conn {
    session: String,
    send: Sender<Out>,
}

enum Out {
    Message(Vec<u8>),
    Close,
}

/// The apps connected now
#[derive(Default)]
pub struct Hub {
    conns: Arc<Mutex<HashMap<u64, Conn>>>,
    next: Mutex<u64>,
}

impl Hub {
    fn each(&self, f: impl Fn(&Conn) -> Option<Out>) {
        let conns = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        for c in conns.values() {
            if let Some(o) = f(c) {
                let _ = c.send.send(o);
            }
        }
    }

    /// How many apps are connected
    pub fn connected(&self) -> usize {
        self.conns.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Something of the account's changed: every app syncs
    pub fn sync_vault(&self, user: &str) {
        let msg = notification(kind::VAULT, vec![("UserId".into(), Pack::Str(user.into())), ("Date".into(), now_time())], None);
        self.each(|_| Some(Out::Message(msg.clone())));
    }

    /// One item or folder changed; the app that made the change (`context`,
    /// its device id) ignores its own
    pub fn changed(&self, kind: i64, id: &str, user: &str, context: Option<&str>) {
        let mut payload = vec![("Id".into(), Pack::Str(id.into())), ("UserId".into(), Pack::Str(user.into())), ("RevisionDate".into(), now_time())];
        if matches!(kind, kind::CIPHER_CREATE | kind::CIPHER_UPDATE | kind::CIPHER_DELETE) {
            payload.push(("OrganizationId".into(), Pack::Nil));
            payload.push(("CollectionIds".into(), Pack::Nil));
        }
        let msg = notification(kind, payload, context);
        self.each(|_| Some(Out::Message(msg.clone())));
    }

    fn log_out_where(&self, pick: impl Fn(&Conn) -> bool) {
        let msg = notification(kind::LOG_OUT, vec![("UserId".into(), Pack::Nil)], None);
        self.each(|c| pick(c).then(|| Out::Message(msg.clone())));
        self.each(|c| pick(c).then_some(Out::Close));
    }

    /// One session signed out
    pub fn log_out(&self, session: &str) {
        self.log_out_where(|c| c.session == session);
    }

    /// Passwords closed: every app logs out and wipes its copy
    pub fn log_out_all(&self) {
        self.log_out_where(|_| true);
    }

    /// A WebSocket for an authenticated session
    pub fn upgrade(&self, req: &Request, session: &str, _user: &str) -> Response {
        let key = req.header("sec-websocket-key").unwrap_or("");
        let is_ws = req.header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) && !key.is_empty();
        if !is_ws {
            return Response::bare(400);
        }
        let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
        let (tx, rx) = channel();
        let id = {
            let mut n = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        self.conns.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Conn { session: session.to_string(), send: tx });
        let conns = self.conns.clone();
        Response::new(101)
            .with("upgrade", "websocket")
            .with("connection", "Upgrade")
            .with("sec-websocket-accept", &accept)
            .upgrade(Box::new(move |stream| {
                run(stream, rx);
                conns.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            }))
    }
}

// one connection: the SignalR handshake, then messages out and pings both ways
fn run(stream: Box<dyn Duplex>, rx: Receiver<Out>) {
    use tungstenite::protocol::{Message, Role, WebSocket};
    stream.set_timeout(Some(Duration::from_millis(250)));
    let mut ws = WebSocket::from_raw_socket(stream, Role::Server, None);
    let mut shaken = false;
    let mut last_ping = Instant::now();
    loop {
        match ws.read() {
            Ok(Message::Text(t)) if !shaken => {
                // {"protocol":"messagepack","version":1}\x1e: only MessagePack is spoken
                if !t.contains("\"messagepack\"") {
                    let _ = ws.send(Message::text("{\"error\":\"only messagepack\"}\u{1e}"));
                    return;
                }
                shaken = true;
                if ws.send(Message::text("{}\u{1e}")).is_err() {
                    return;
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        if !shaken {
            continue;
        }
        loop {
            match rx.try_recv() {
                Ok(Out::Message(m)) => {
                    if ws.send(Message::binary(m)).is_err() {
                        return;
                    }
                }
                Ok(Out::Close) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
            }
        }
        if last_ping.elapsed() >= PING {
            last_ping = Instant::now();
            if ws.send(Message::binary(frame(&Pack::Array(vec![Pack::Int(6)])))).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msgpack() {
        let mut out = Vec::new();
        Pack::Array(vec![Pack::Int(6)]).encode(&mut out);
        assert_eq!(out, [0x91, 0x06]);
        let f = frame(&Pack::Array(vec![Pack::Int(6)]));
        assert_eq!(f, [0x02, 0x91, 0x06], "length, then the message");
        let mut out = Vec::new();
        Pack::Map(vec![("Type".into(), Pack::Int(11)), ("x".into(), Pack::Nil), ("n".into(), Pack::Int(-1)), ("b".into(), Pack::Int(300))]).encode(&mut out);
        assert_eq!(out, [0x84, 0xa4, b'T', b'y', b'p', b'e', 0x0b, 0xa1, b'x', 0xc0, 0xa1, b'n', 0xff, 0xa1, b'b', 0xd3, 0, 0, 0, 0, 0, 0, 1, 0x2c]);
        let long = "a".repeat(200);
        let mut out = Vec::new();
        Pack::Str(long.clone()).encode(&mut out);
        assert_eq!(&out[..2], &[0xd9, 200]);
        // a long message's length takes two varint bytes
        let big = frame(&Pack::Str("a".repeat(300)));
        assert_eq!(&big[..2], &[0xaf, 0x02], "303 = 0x12f");
        let mut out = Vec::new();
        Pack::Time(1, 2).encode(&mut out);
        assert_eq!(out, [0xc7, 12, 0xff, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn notifications() {
        let n = notification(kind::LOG_OUT, vec![("UserId".into(), Pack::Nil)], Some("dev"));
        // [1, {}, nil, "ReceiveMessage", [{Type: 11, Payload: {...}, ContextId: "dev"}]]
        assert_eq!(&n[1..5], &[0x95, 0x01, 0x80, 0xc0]);
        assert!(n.windows(14).any(|w| w == b"ReceiveMessage"));
        assert!(n.windows(3).any(|w| w == b"dev"));
    }
}
