//! What the loopback servers promise their callers: a request is read only
//! within its bounds (its head, its body, one Host) and anything odd is refused, its
//! query is decoded or refused, and an answer never lets a header split
//! the head and always says not to keep, sniff or refer
use commonty_loopback::http::{decode, read, write, Error, Request, Response, MOST_HEAD};
use std::io::BufReader;

fn parse(raw: &[u8], most_body: usize) -> Result<Request, Error> {
    read(&mut BufReader::new(raw), most_body)
}

#[test]
fn a_request_is_read_with_its_query_and_body() {
    let r = parse(b"POST /api/x?a=1&name=b%20c+d HTTP/1.1\r\nHost: localhost\r\nContent-Length: 3\r\n\r\nabc", 16).unwrap();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/api/x"));
    assert_eq!(r.param("name").as_deref(), Some("b c d"));
    assert_eq!(r.header("host"), Some("localhost"));
    assert_eq!(r.body, b"abc");
}

#[test]
fn what_is_too_large_or_odd_is_refused() {
    assert_eq!(parse(b"", 16), Err(Error::Closed));
    assert_eq!(parse(b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 17\r\n\r\n", 16), Err(Error::TooLarge));
    assert!(matches!(parse(b"GET / HTTP/1.1\r\n\r\n", 16), Err(Error::Bad(_))), "no Host");
    let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(MOST_HEAD));
    assert!(matches!(parse(long.as_bytes(), 16), Err(Error::Bad(_))));
    assert!(matches!(parse(b"GET / HTTP/1.1\n\n", 16), Err(Error::Bad(_))));
}

#[test]
fn a_query_decodes_or_is_refused() {
    assert_eq!(decode("a%2Fb+c").as_deref(), Some("a/b c"));
    assert_eq!(decode("%zz"), None);
    assert_eq!(decode("%"), None);
    assert_eq!(decode("%ff"), None);
}

#[test]
fn an_answer_keeps_its_head_whole() {
    let mut resp = Response::text(200, "text/plain", "hi").with("x-bad", "a\r\nx-injected: x").with("x-ok", "1");
    let mut out = Vec::new();
    write(&mut out, &mut resp, true).unwrap();
    let text = String::from_utf8(out).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(!head.contains("x-injected") && head.contains("x-ok: 1"));
    for h in ["content-length: 2", "cache-control: no-store", "x-content-type-options: nosniff", "referrer-policy: no-referrer", "connection: close"] {
        assert!(head.contains(h), "{h}");
    }
    assert_eq!(body, "hi");
}
