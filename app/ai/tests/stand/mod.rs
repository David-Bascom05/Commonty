//! A provider that is a stand-in on this computer
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Lists one model and answers each chat, with a price where it was sent one; gives each chat's body
pub fn provider() -> (u16, Receiver<Value>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, asked) = channel();
    std::thread::spawn(move || for s in l.incoming().flatten() {
        let mut r = BufReader::new(s);
        let (mut line, mut long, mut post) = (String::new(), 0, false);
        while r.read_line(&mut line).unwrap_or(0) > 2 {
            post |= line.starts_with("POST");
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                long = n.trim().parse().unwrap();
            }
            line.clear();
        }
        let mut body = vec![0; long];
        r.read_exact(&mut body).unwrap();
        let mut s = r.into_inner();
        let says = if post {
            let body: Value = serde_json::from_slice(&body).unwrap();
            let knows = ["SECRET-MAIL", "PRICE"].iter().any(|w| body.to_string().contains(w));
            let _ = tx.send(body);
            if knows {
                "data: {\"choices\":[{\"delta\":{\"content\":\"PRICE 42 euros\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            } else {
                "data: {\"choices\":[{\"delta\":{\"content\":\"No idea\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            }
        } else {
            r#"{"data":[{"id":"m"}]}"#
        };
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{says}", says.len());
    });
    (port, asked)
}

pub fn within(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
