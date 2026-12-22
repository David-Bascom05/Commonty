//! Talking to a running Cloud Hypervisor: its REST API (HTTP/1.1 on a Unix
//! socket) and its vsock (a Unix socket the host connects to, then
//! `CONNECT <port>`). Our own small client over any byte stream, so the box
//! can speak through a pipe running as the VM's user. Every answer is
//! bounded; the caller's stream carries the deadline.
use std::io::{BufRead, BufReader, Read, Write};

/// The most an answer may be: the API's are small JSON documents
const ANSWER_MAX: u64 = 1 << 20;

/// One request, `Connection: close`, and its status and body. `path` is
/// one of ours (`/api/v1/vm.power-button`), never a caller's
pub fn request(stream: impl Read + Write, method: &str, path: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), String> {
    if !path.starts_with("/api/v1/") || !path[8..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return Err("an odd API path".into());
    }
    if !matches!(method, "GET" | "PUT") {
        return Err("an odd API method".into());
    }
    let mut s = stream;
    let body = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).and_then(|_| s.flush()).map_err(|e| format!("the VM's API: {e}"))?;
    let mut r = BufReader::new(s.take(ANSWER_MAX + 8192));
    let mut line = String::new();
    r.read_line(&mut line).map_err(|e| format!("the VM's API: {e}"))?;
    let status: u16 = line
        .strip_prefix("HTTP/1.1 ")
        .and_then(|l| l.get(..3))
        .and_then(|c| c.parse().ok())
        .ok_or("the VM's API answered oddly")?;
    let mut length: Option<u64> = None;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| format!("the VM's API: {e}"))? == 0 {
            return Err("the VM's API closed early".into());
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                length = v.trim().parse().ok();
            }
        }
    }
    let mut out = Vec::new();
    match length {
        Some(n) if n > ANSWER_MAX => return Err("the VM's API answered too much".into()),
        Some(n) => {
            out.resize(n as usize, 0);
            r.read_exact(&mut out).map_err(|e| format!("the VM's API: {e}"))?;
        }
        None => {
            r.take(ANSWER_MAX).read_to_end(&mut out).map_err(|e| format!("the VM's API: {e}"))?;
        }
    }
    Ok((status, out))
}

/// The answer's body when the API did what was asked (2xx)
pub fn ok(answer: (u16, Vec<u8>)) -> Result<Vec<u8>, String> {
    match answer {
        (200..=299, b) => Ok(b),
        (code, b) => Err(format!(
            "the VM refused ({code}): {}",
            String::from_utf8_lossy(&b).chars().filter(|c| !c.is_control()).take(200).collect::<String>()
        )),
    }
}

/// On the host's end of a VM's vsock socket: the guest's `port`, once
/// Cloud Hypervisor says it is connected (`OK <host port>`)
pub fn connect(stream: &mut (impl Read + Write), port: u32) -> Result<(), String> {
    stream.write_all(format!("CONNECT {port}\n").as_bytes()).and_then(|_| stream.flush()).map_err(|e| format!("vsock: {e}"))?;
    // byte by byte: what follows the line is the guest's, never read here
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while line.len() < 64 {
        match stream.read(&mut b) {
            Ok(1) if b[0] == b'\n' => break,
            Ok(1) => line.push(b[0]),
            _ => return Err(format!("nothing listens on the guest's port {port}")),
        }
    }
    if line.starts_with(b"OK ") {
        Ok(())
    } else {
        Err(format!("nothing listens on the guest's port {port}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Duplex {
        sent: Vec<u8>,
        answer: Cursor<Vec<u8>>,
    }
    impl Read for Duplex {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.answer.read(b)
        }
    }
    impl Write for Duplex {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.sent.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn duplex(answer: &str) -> Duplex {
        Duplex { sent: vec![], answer: Cursor::new(answer.as_bytes().to_vec()) }
    }

    #[test]
    fn a_request_and_its_answer() {
        let mut d = duplex("HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n{\"a\":1}extra");
        let (code, body) = request(&mut d, "PUT", "/api/v1/vm.resize-disk", Some("{\"id\":\"home\"}")).unwrap();
        assert_eq!((code, body.as_slice()), (200, &b"{\"a\":1}"[..]));
        let sent = String::from_utf8(d.sent).unwrap();
        assert!(sent.starts_with("PUT /api/v1/vm.resize-disk HTTP/1.1\r\n") && sent.ends_with("\r\n\r\n{\"id\":\"home\"}"), "{sent}");
        assert!(ok((204, vec![])).is_ok() && ok((500, b"no".to_vec())).is_err());
    }

    #[test]
    fn odd_requests_and_answers_are_refused() {
        assert!(request(duplex(""), "PUT", "/api/v1/vm.boot\r\nX: y", None).is_err());
        assert!(request(duplex(""), "DELETE", "/api/v1/vm.boot", None).is_err());
        assert!(request(duplex("SSH-2.0\r\n"), "GET", "/api/v1/vm.info", None).is_err());
        let big = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", ANSWER_MAX + 1);
        assert!(request(duplex(&big), "GET", "/api/v1/vm.info", None).is_err());
    }

    #[test]
    fn vsock_connect() {
        let mut d = duplex("OK 1073741824\n{\"return\":{}}\n");
        connect(&mut d, 1024).unwrap();
        assert_eq!(d.sent, b"CONNECT 1024\n");
        let mut rest = String::new();
        d.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "{\"return\":{}}\n", "the guest's bytes are left for the caller");
        assert!(connect(&mut duplex(""), 1024).is_err());
        assert!(connect(&mut duplex("ERR\n"), 1024).is_err());
    }
}
