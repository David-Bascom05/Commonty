//! A key over plain HTTP, to a server of the home: in a file of its own, as
//! the proxy is the whole process's.
use commonty_ai::provider::{Http, Request};
use std::io::{Read, Write};
use std::net::TcpListener;

fn server(says: &'static str) -> (u16, std::sync::mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let mut b = [0; 4096];
        let n = s.read(&mut b).unwrap_or(0);
        let _ = tx.send(String::from_utf8_lossy(&b[..n]).into_owned());
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{says}", says.len());
    });
    (port, asked)
}

#[test]
fn a_key_over_plain_http_passes_no_proxy() {
    let ((home, at_home), (proxy, at_proxy)) = (server("home"), server("proxy"));
    for k in ["NO_PROXY", "no_proxy"] {
        std::env::remove_var(k);
    }
    for k in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy"] {
        std::env::set_var(k, format!("http://127.0.0.1:{proxy}"));
    }
    let r = Request { method: "GET", url: format!("http://127.0.0.1:{home}/v1/models"), headers: vec![("authorization".into(), "Bearer sk-home".into())], body: None };
    let sent = commonty_app_ai::Https.send(&r);
    assert!(at_proxy.try_recv().is_err(), "the proxy saw it");
    let mut said = String::new();
    sent.unwrap().1.read_to_string(&mut said).unwrap();
    assert_eq!(said, "home");
    assert!(at_home.recv().unwrap().contains("sk-home"));
}
