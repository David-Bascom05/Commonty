// The way out for the sign-in window alone (src/out/signin.rs), on this
// machine: what a page may not lead to is refused, and its time ends. What does
// go, and beside a closed computer, is tests/network/way-out-device.py's.
#![cfg(target_os = "linux")]
use base64::Engine;
use commonty_network::out::signin::{serve, wifi, LASTS, USER};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn asks(at: SocketAddr, what: &str, password: Option<&str>) -> String {
    let mut s = TcpStream::connect(at).await.unwrap();
    let word = password.map(|p| format!("Proxy-Authorization: Basic {}\r\n", base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{p}")))).unwrap_or_default();
    s.write_all(format!("{what} HTTP/1.1\r\n{word}\r\n").as_bytes()).await.unwrap();
    let mut b = String::new();
    s.read_to_string(&mut b).await.unwrap();
    b.lines().next().unwrap_or("").to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_on_this_computer_is_reached_and_nobody_gets_in_without_the_password() {
    if wifi().is_none() {
        return eprintln!("this machine is on no network");
    }
    // a program of this computer's, which must never hear of it
    let own = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = own.local_addr().unwrap().port();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let served = tokio::spawn(async move { serve(l, "secret", vec![], commonty_network::out::signin::clock).await });
    for p in [None, Some(""), Some("secre"), Some("secrets")] {
        assert!(asks(at, "GET http://127.0.0.1/", p).await.contains(" 407 "), "{p:?}");
    }
    for to in ["127.0.0.1", "[::1]", "[::ffff:127.0.0.1]", "0.0.0.0", "100.64.0.9", "10.255.255.1", "169.254.169.254"] {
        for what in [format!("GET http://{to}:{port}/"), format!("CONNECT {to}:{port}")] {
            assert!(asks(at, &what, Some("secret")).await.contains(" 403 "), "{what}");
        }
    }
    for what in ["CONNECT 1.1.1.1:25", "CONNECT 1.1.1.1:22", "GET http://1.1.1.1:53/"] {
        assert!(asks(at, what, Some("secret")).await.contains(" 403 "), "{what}");
    }
    for what in ["GET file:///etc/passwd", "GET ftp://a/", "GET /", "CONNECT", "GET http://a@127.0.0.1/"] {
        assert!(asks(at, what, Some("secret")).await.contains(" 400 "), "{what}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), own.accept()).await.is_err());
    served.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn it_ends_when_its_time_is_up_also_when_the_computer_slept_meanwhile() {
    if wifi().is_none() {
        return eprintln!("this machine is on no network");
    }
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    let now = Arc::new(AtomicU64::new(50));
    let clock = now.clone();
    let served = tokio::spawn(async move { serve(l, "secret", vec![], move || Duration::from_secs(clock.load(SeqCst))).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    now.store(49 + LASTS.as_secs(), SeqCst);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!served.is_finished());
    now.store(50 + LASTS.as_secs(), SeqCst);
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), served).await.unwrap().unwrap(), "time");
    assert!(TcpStream::connect(at).await.is_err());
}
