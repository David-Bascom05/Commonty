//! `commonty` with a limited key instead of the app's own socket (git.md,
//! Programs): each request and its answer framed as on the socket, carried in
//! one HTTP exchange with the app's loopback address

use std::io::{Read, Write};
use std::net::TcpStream;

/// Where the loopback address takes the command's requests
pub const PATH: &str = "/commonty";
/// The key, `<id>:<secret>`, and the address, `http://127.0.0.1:<port>`
pub const KEY: &str = "COMMONTY_KEY";
pub const ADDRESS: &str = "COMMONTY_ADDRESS";

/// What the app answered
pub struct Answered;

impl Answered {
    pub const KIND: &'static str = "application/x-commonty";
}

const MOST_HEAD: usize = 16 << 10;

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

// the loopback host and port of an address: a key's secret goes nowhere else
fn host(address: &str) -> Result<&str, String> {
    let rest = address.strip_prefix("http://").ok_or("the address is http://127.0.0.1:<port>")?;
    let host = rest.split('/').next().unwrap_or_default();
    let port = host.strip_prefix("127.0.0.1:").ok_or("a key is only sent to this computer: http://127.0.0.1:<port>")?;
    port.parse::<u16>().map_err(|_| "the address has no port")?;
    Ok(host)
}

// each write a chunk of the body, whose length is not known beforehand
struct Chunked<'a>(&'a mut TcpStream);

impl Write for Chunked<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if !b.is_empty() {
            write!(self.0, "{:x}\r\n", b.len())?;
            self.0.write_all(b)?;
            self.0.write_all(b"\r\n")?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Sends what `frames` writes, with `key`, and returns what follows the
/// answer's head
pub fn send(address: &str, key: &str, frames: impl FnOnce(&mut dyn Write) -> Result<(), String>) -> Result<Box<dyn Read + Send>, String> {
    let host = host(address)?;
    let down = |e: std::io::Error| format!("Commonty does not answer at {host} (running and unlocked?): {e}");
    let mut s = TcpStream::connect(host).map_err(down)?;
    let head = format!(
        "POST {PATH} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Basic {}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        base64(key.as_bytes())
    );
    s.write_all(head.as_bytes()).map_err(down)?;
    // a refusal may come before the body is taken: its words are still read
    let sent = frames(&mut Chunked(&mut s)).and_then(|()| s.write_all(b"0\r\n\r\n").map_err(down));
    let mut head = Vec::new();
    let mut byte = [0u8];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > MOST_HEAD || !matches!(s.read(&mut byte), Ok(1)) {
            sent?;
            return Err("the answer was cut short".into());
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let status = head.split_whitespace().nth(1).unwrap_or_default().to_string();
    let length = head
        .lines()
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")))
        .and_then(|(_, v)| v.trim().parse::<u64>().ok());
    if status != "200" {
        let mut why = String::new();
        let _ = s.take(length.unwrap_or(1 << 10).min(1 << 10)).read_to_string(&mut why);
        return Err(why.trim().to_string());
    }
    sent?;
    Ok(Box::new(s.take(length.ok_or("the answer has no length")?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_sent_to_this_computer_alone() {
        assert_eq!(base64(b"id:secret"), "aWQ6c2VjcmV0");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(host("http://127.0.0.1:41732/ann/"), Ok("127.0.0.1:41732"));
        for elsewhere in ["http://git.commonty.org", "http://127.0.0.1.evil.example:80", "http://10.0.0.1:41732", "https://127.0.0.1:1"] {
            assert!(host(elsewhere).is_err(), "{elsewhere}");
        }
    }
}
