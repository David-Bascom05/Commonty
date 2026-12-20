//! What commonty-nat promises the VM test across two NATs (tests/transport):
//! `owner` prints the owner's key pair the relay box reads as its members
//! file; `cf` says "cf ready" and counts every frame sent through it on
//! /count; anything else prints its usage and nothing on stdout.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const NAT: &str = env!("CARGO_BIN_EXE_commonty-nat");
const WAIT: Duration = Duration::from_secs(10);

// kills the child when the test ends, however it ends
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(args: &[&str], ready: &str) -> Running {
    start_seeing(args, ready).0
}

// what it printed before its ready line, too
fn start_seeing(args: &[&str], ready: &str) -> (Running, Vec<String>) {
    let mut child = Command::new(NAT).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let running = Running(child);
    let mut seen = Vec::new();
    loop {
        let line = rx.recv_timeout(WAIT).expect("no ready line");
        if line == ready {
            return (running, seen);
        }
        seen.push(line);
    }
}


fn http(port: u16, method: &str, path: &str, body: &[u8]) -> (String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(WAIT)).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nhost: x\r\ncontent-length: {}\r\n\r\n", body.len()).unwrap();
    s.write_all(body).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_string(), body.to_string())
}

#[test]
fn owner_prints_the_same_key_pair_every_time() {
    let run = || Command::new(NAT).arg("owner").output().unwrap();
    let (a, b) = (run(), run());
    assert!(a.status.success());
    assert_eq!(a.stdout, b.stdout);
    let line = String::from_utf8(a.stdout).unwrap();
    let parts: Vec<&str> = line.trim_end().split(' ').collect();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], parts[1], "owner and root are the same key");
    assert_eq!(parts[0].len(), 64);
    assert!(parts[0].bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
}

#[test]
fn an_unknown_part_prints_its_usage_and_nothing_else() {
    for args in [&[][..], &["nope"][..]] {
        let out = Command::new(NAT).args(args).output().unwrap();
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("nat relay|cf|"));
    }
}

#[test]
fn the_cloudflare_stand_in_counts_every_frame_sent_through_it() {
    // any free port, as the stand-in says it bound (never one picked first
    // and then freed, which another process may take)
    let (_cf, seen) = start_seeing(&["cf", "127.0.0.1:0"], "cf ready");
    let port: u16 = seen.iter().find_map(|l| l.strip_prefix("cf listening 127.0.0.1:")?.parse().ok()).expect("its address");
    assert_eq!(http(port, "GET", "/count", b""), ("HTTP/1.1 200 OK".to_string(), "0".to_string()));
    // to a box that never connected: nothing comes back, but it is counted
    let (status, _) = http(port, "POST", "/relay/send/nobox", b"frame");
    assert_eq!(status, "HTTP/1.1 503 Unavailable");
    assert_eq!(http(port, "GET", "/count", b"").1, "1");
    assert_eq!(http(port, "GET", "/elsewhere", b"").0, "HTTP/1.1 503 Unavailable");
    assert_eq!(http(port, "GET", "/count", b"").1, "1");
}
