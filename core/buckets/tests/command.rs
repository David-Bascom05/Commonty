//! The client behind `commonty-s3` against the server on loopback, and a
//! server that is away, slow or wrong: a download gives up and leaves nothing.

mod common;

use commonty_buckets::client::{Remote, Want, PART};
use commonty_buckets::http::router;
use common::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn want(data: &[u8]) -> Want {
    Want { sha256: Some(sha(data)), floor: 0, ..Want::default() }
}

#[test]
fn puts_gets_lists_and_deletes_by_size_with_a_key() {
    let t = Test::new();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let key = t.everything(now);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let app = router(t.server.clone());
    runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
    let remote = Remote::new(&endpoint, Some((key.id.clone(), key.secret.clone()))).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let small = b"a small file".to_vec();
    // over one part, so it goes up in two
    let large: Vec<u8> = (0..PART + 1000).map(|i| (i % 251) as u8).collect();
    for (name, data) in [("small", &small), ("large", &large)] {
        std::fs::write(dir.path().join(name), data).unwrap();
        remote.put("docs", &format!("sha256/{name} +é"), &dir.path().join(name)).unwrap();
        let back = dir.path().join(format!("{name}.back"));
        assert_eq!(remote.get("docs", &format!("sha256/{name} +é"), &back, &want(data)).unwrap(), data.len() as u64);
        assert!(std::fs::read(back).unwrap() == *data);
    }
    let listed = remote.list("docs", "sha256/").unwrap();
    assert_eq!(listed.iter().map(|l| l.size).sum::<u64>(), (small.len() + large.len()) as u64);

    // another file than asked for is not kept
    let back = dir.path().join("wrong");
    assert!(remote.get("docs", "sha256/small +é", &back, &want(b"else")).unwrap_err().contains("SHA-256"));
    assert!(!back.exists() && !back.with_extension("partial").exists());

    assert!(remote.get("docs", "sha256/none", &back, &want(&small)).unwrap_err().contains("404"));
    let stranger = Remote::new(&endpoint, Some((key.id.clone(), "not the secret".into()))).unwrap();
    assert!(stranger.list("docs", "").unwrap_err().contains("SignatureDoesNotMatch"));

    assert_eq!(remote.prune("docs", "sha256/", None, Some(0)).unwrap().len(), 2);
    assert!(remote.list("docs", "").unwrap().is_empty());
}

/// Answers one request with `reply`, then holds the connection open.
fn stuck(reply: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let _ = stream.read(&mut [0; 4096]);
        let _ = stream.write_all(reply);
        std::thread::sleep(Duration::from_secs(20));
    });
    endpoint
}

#[test]
fn a_server_away_slow_or_short_never_holds_a_download() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("file");
    let soon = Want {
        sha256: None,
        connect: Duration::from_millis(500),
        floor: 1_000_000,
        window: Duration::from_millis(300),
        max: Duration::from_secs(3),
    };
    let gives_up = |endpoint: String, want: &Want| {
        let started = Instant::now();
        let said = Remote::new(&endpoint, None).unwrap().get("b", "n", &to, want).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5), "{said} after {:?}", started.elapsed());
        assert!(!to.exists() && !to.with_extension("partial").exists(), "{said}");
        said
    };
    // nothing listens there
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    gives_up(format!("http://{closed}"), &soon);
    // takes the request and says nothing
    gives_up(stuck(b""), &soon);
    // sends a little and stops
    let part = b"HTTP/1.1 200 OK\r\ncontent-length: 1000000\r\n\r\nhello";
    assert!(gives_up(stuck(part), &soon).contains("slow"));
    // the whole time, with no floor
    let patient = Want { floor: 0, max: Duration::from_secs(1), ..soon };
    gives_up(stuck(part), &patient);
}
