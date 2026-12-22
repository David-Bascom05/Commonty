//! HTTP/1.1, as much as the Bitwarden apps on this device speak: one
//! request at a time on a connection, bodies by length or chunked, every
//! size bounded. Strict: anything odd closes the connection

use std::io::{BufRead, BufReader, Read, Write};

/// The most a request's line and headers may take
pub const MOST_HEAD: usize = 16 * 1024;
/// The most headers a request may have
pub const MOST_HEADERS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// the path, without the query
    pub path: String,
    /// what followed `?`, raw
    pub query: String,
    /// names lowercased, in the order sent
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// the client asked to close after this answer (or spoke HTTP/1.0)
    pub close: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The query's values, percent-decoded
    pub fn param(&self, name: &str) -> Option<String> {
        self.query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k)? == name).then(|| decode(v)).flatten()
        })
    }
}

/// `%xx` and `+` decoded; None for a bad escape or text that is not UTF-8
pub fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// the connection ended before a request began: not an error
    Closed,
    /// a malformed or oversized request: answered 400 and closed
    Bad(&'static str),
    /// the body is larger than allowed: answered 413 and closed
    TooLarge,
    Io(String),
}

fn token_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

// one line ending in CRLF, at most `room` bytes counting the line end
fn line<R: BufRead>(r: &mut R, room: &mut usize) -> Result<Option<String>, Error> {
    let mut buf = Vec::new();
    let mut limited = r.take(*room as u64 + 1);
    let n = limited.read_until(b'\n', &mut buf).map_err(|e| Error::Io(e.to_string()))?;
    if n == 0 {
        return Ok(None);
    }
    if n > *room || !buf.ends_with(b"\r\n") {
        return Err(if n > *room { Error::Bad("request head too large") } else { Error::Bad("a line without CRLF") });
    }
    *room -= n;
    buf.truncate(buf.len() - 2);
    if buf.iter().any(|&c| c == b'\r' || c == b'\n' || c == 0) {
        return Err(Error::Bad("a stray control character"));
    }
    String::from_utf8(buf).map(Some).map_err(|_| Error::Bad("a line that is not UTF-8"))
}

/// Reads one request; `most_body` bounds its body
pub fn read<R: Read>(r: &mut BufReader<R>, most_body: usize) -> Result<Request, Error> {
    let mut room = MOST_HEAD;
    let first = match line(r, &mut room) {
        Ok(Some(l)) => l,
        Ok(None) => return Err(Error::Closed),
        Err(Error::Io(e)) => return Err(Error::Io(e)),
        Err(e) => return Err(e),
    };
    let mut parts = first.split(' ');
    let (method, target, version) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(t), Some(v), None) => (m, t, v),
        _ => return Err(Error::Bad("a malformed request line")),
    };
    if method.is_empty() || !method.bytes().all(|c| c.is_ascii_uppercase()) {
        return Err(Error::Bad("a malformed method"));
    }
    let http10 = match version {
        "HTTP/1.1" => false,
        "HTTP/1.0" => true,
        _ => return Err(Error::Bad("not HTTP/1.x")),
    };
    if !target.starts_with('/') || !target.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(Error::Bad("a target that is not a path"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = Vec::new();
    loop {
        let l = line(r, &mut room)?.ok_or(Error::Bad("the head ended early"))?;
        if l.is_empty() {
            break;
        }
        if headers.len() == MOST_HEADERS {
            return Err(Error::Bad("too many headers"));
        }
        let (name, value) = l.split_once(':').ok_or(Error::Bad("a header without a colon"))?;
        if name.is_empty() || !name.bytes().all(token_char) {
            return Err(Error::Bad("a malformed header name"));
        }
        let value = value.trim_matches(|c| c == ' ' || c == '\t');
        if value.bytes().any(|c| c < 0x20 && c != b'\t' || c == 0x7f) {
            return Err(Error::Bad("a control character in a header"));
        }
        headers.push((name.to_ascii_lowercase(), value.to_string()));
    }
    let find = |n: &str| headers.iter().filter(|(h, _)| h == n).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    let lengths = find("content-length");
    let codings = find("transfer-encoding");
    if find("host").len() != 1 {
        return Err(Error::Bad("not exactly one Host"));
    }
    let body = match (lengths.as_slice(), codings.as_slice()) {
        ([], []) => Vec::new(),
        ([n], []) => {
            if n.is_empty() || n.len() > 12 || !n.bytes().all(|c| c.is_ascii_digit()) {
                return Err(Error::Bad("a malformed Content-Length"));
            }
            let n: usize = n.parse().map_err(|_| Error::Bad("a malformed Content-Length"))?;
            if n > most_body {
                return Err(Error::TooLarge);
            }
            let mut body = vec![0; n];
            r.read_exact(&mut body).map_err(|e| Error::Io(e.to_string()))?;
            body
        }
        ([], [c]) if c.eq_ignore_ascii_case("chunked") => chunked(r, most_body)?,
        _ => return Err(Error::Bad("an unsupported body framing")),
    };
    let connection = find("connection").join(",").to_ascii_lowercase();
    let close = if http10 { !connection.contains("keep-alive") } else { connection.split(',').any(|t| t.trim() == "close") };
    Ok(Request { method: method.into(), path: path.into(), query: query.into(), headers, body, close })
}

fn chunked<R: Read>(r: &mut BufReader<R>, most_body: usize) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    loop {
        let mut room = 64;
        let size = line(r, &mut room)?.ok_or(Error::Bad("the body ended early"))?;
        let size = size.split(';').next().unwrap_or("");
        if size.is_empty() || size.len() > 8 || !size.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Bad("a malformed chunk size"));
        }
        let n = usize::from_str_radix(size, 16).map_err(|_| Error::Bad("a malformed chunk size"))?;
        if n == 0 {
            // no trailers are taken
            let mut room = 2;
            return match line(r, &mut room)? {
                Some(l) if l.is_empty() => Ok(body),
                _ => Err(Error::Bad("trailers")),
            };
        }
        if body.len() + n > most_body {
            return Err(Error::TooLarge);
        }
        let start = body.len();
        body.resize(start + n, 0);
        r.read_exact(&mut body[start..]).map_err(|e| Error::Io(e.to_string()))?;
        let mut crlf = [0u8; 2];
        r.read_exact(&mut crlf).map_err(|e| Error::Io(e.to_string()))?;
        if &crlf != b"\r\n" {
            return Err(Error::Bad("a chunk without CRLF"));
        }
    }
}

/// What takes the connection over after a 101 answer (a WebSocket)
pub type Takeover = Box<dyn FnOnce(Box<dyn crate::server::Duplex>) + Send>;

/// A takeover, beside an answer: never compared or copied
#[derive(Default)]
pub struct Upgrade(pub Option<Takeover>);

impl std::fmt::Debug for Upgrade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "Upgrade(..)" } else { "Upgrade(None)" })
    }
}

impl Clone for Upgrade {
    fn clone(&self) -> Self {
        Upgrade(None)
    }
}

impl PartialEq for Upgrade {
    fn eq(&self, other: &Self) -> bool {
        self.0.is_none() && other.0.is_none()
    }
}

impl Eq for Upgrade {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub upgrade: Upgrade,
}

impl Response {
    pub fn new(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Vec::new(), upgrade: Upgrade(None) }
    }

    /// A 101 answer whose connection `then` takes over once it is written
    pub fn upgrade(mut self, then: Takeover) -> Response {
        self.upgrade = Upgrade(Some(then));
        self
    }

    /// An answer with nothing in it: what every refusal before the secret is
    pub fn bare(status: u16) -> Response {
        Response::new(status)
    }

    pub fn json(status: u16, v: &serde_json::Value) -> Response {
        Response::new(status).with("content-type", "application/json; charset=utf-8").body(v.to_string().into_bytes())
    }

    pub fn text(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Response {
        Response::new(status).with("content-type", content_type).body(body.into())
    }

    pub fn with(mut self, name: &str, value: &str) -> Response {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn body(mut self, body: Vec<u8>) -> Response {
        self.body = body;
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// Writes an answer; `close` adds `Connection: close`
pub fn write<W: Write>(w: &mut W, resp: &Response, close: bool) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
    for (n, v) in &resp.headers {
        // a header value is ours, but never let one split the head
        if n.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            continue;
        }
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    if resp.status != 101 {
        head.push_str(&format!("content-length: {}\r\n", resp.body.len()));
    }
    head.push_str("cache-control: no-store\r\nx-content-type-options: nosniff\r\nreferrer-policy: no-referrer\r\n");
    if close {
        head.push_str("connection: close\r\n");
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())?;
    w.write_all(&resp.body)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &[u8]) -> Result<Request, Error> {
        read(&mut BufReader::new(raw), 1024)
    }

    #[test]
    fn requests() {
        let r = parse(b"POST /s/api/x?a=1&b=two%20words HTTP/1.1\r\nHost: 127.0.0.1:9\r\nContent-Length: 3\r\nX-A:  v \r\n\r\nabc").unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.body.as_slice()), ("POST", "/s/api/x", &b"abc"[..]));
        assert_eq!(r.param("b").as_deref(), Some("two words"));
        assert_eq!(r.header("x-a"), Some("v"));
        assert!(!r.close);
        let r = parse(b"PUT / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.body, b"abcde");
        assert!(r.close);
        assert!(parse(b"GET / HTTP/1.0\r\nHost: h\r\n\r\n").unwrap().close);
        assert_eq!(parse(b""), Err(Error::Closed));
    }

    #[test]
    fn refusals() {
        let bad: &[&[u8]] = &[
            b"GET / HTTP/2\r\nHost: h\r\n\r\n",
            b"GET http://x/ HTTP/1.1\r\nHost: h\r\n\r\n",
            b"GET / HTTP/1.1\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
            b"GET / HTTP/1.1\nHost: h\n\n",
            b"get / HTTP/1.1\r\nHost: h\r\n\r\n",
            b"GET /  HTTP/1.1\r\nHost: h\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: h\r\n folded\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: h\r\nBad Name: x\r\n\r\n",
            b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nab",
            b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: +1\r\n\r\na",
            b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\na",
            b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: gzip\r\n\r\n",
            b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
            b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nab\r\n0\r\n\r\n",
            b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX: y\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: h\0\r\n\r\n",
        ];
        for raw in bad {
            assert!(matches!(parse(raw), Err(Error::Bad(_))), "{:?}", String::from_utf8_lossy(raw));
        }
        assert_eq!(parse(b"POST / HTTP/1.1\r\nHost: h\r\nContent-Length: 1025\r\n\r\n"), Err(Error::TooLarge));
        let big = format!("POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n", 2000);
        assert_eq!(parse(big.as_bytes()), Err(Error::TooLarge));
        let long = format!("GET /{} HTTP/1.1\r\nHost: h\r\n\r\n", "a".repeat(MOST_HEAD));
        assert!(matches!(parse(long.as_bytes()), Err(Error::Bad(_))));
        let many: String = (0..=MOST_HEADERS).map(|i| format!("X{i}: v\r\n")).collect();
        assert!(matches!(parse(format!("GET / HTTP/1.1\r\nHost: h\r\n{many}\r\n").as_bytes()), Err(Error::Bad(_))));
    }

    // every prefix of a good request, and every byte flipped, ends in a
    // clean answer: no panic, no hang, nothing read past the input
    #[test]
    fn prefixes_and_flips() {
        let good = b"POST /a?b=c HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\n\r\n";
        for n in 0..good.len() {
            let _ = parse(&good[..n]);
        }
        for i in 0..good.len() {
            for bit in 0..8 {
                let mut b = good.to_vec();
                b[i] ^= 1 << bit;
                let _ = parse(&b);
            }
        }
    }

    #[test]
    fn answers() {
        let mut out = Vec::new();
        write(&mut out, &Response::json(200, &serde_json::json!({"a": 1})).with("x-bad", "a\r\nb"), true).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(s.contains("content-length: 7\r\n") && s.contains("connection: close\r\n"));
        assert!(!s.contains("x-bad"), "a header that would split the head is dropped");
        assert!(s.ends_with("\r\n\r\n{\"a\":1}"));
        assert_eq!(decode("a%2Fb+c").as_deref(), Some("a/b c"));
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%ff"), None);
    }
}
