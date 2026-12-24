//! A caller with no key is answered from the headers: its body is never
//! waited for, let alone held.

mod common;

use commonty_buckets::http::router;
use common::Test;
use std::io::{Read, Write};
use std::time::Duration;

#[test]
fn a_body_is_not_read_for_a_signature_that_does_not_stand() {
    let t = Test::new();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let address = listener.local_addr().unwrap();
    let app = router(t.server.clone());
    runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
    let forged = "Authorization: AWS4-HMAC-SHA256 Credential=nobody/20260101/us-east-1/s3/aws4_request, \
                  SignedHeaders=host, Signature=00\r\nx-amz-date: 20260101T000000Z\r\nx-amz-content-sha256: UNSIGNED-PAYLOAD\r\n";
    for authorization in ["", forged] {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        // 100 MiB promised and none of it sent
        write!(stream, "PUT /docs/a HTTP/1.1\r\nHost: x\r\n{authorization}Content-Length: 104857600\r\n\r\n").unwrap();
        let mut answer = [0; 64];
        let n = stream.read(&mut answer).expect("answered without the body");
        let answer = String::from_utf8_lossy(&answer[..n]).into_owned();
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    }
}
