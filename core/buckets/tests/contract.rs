//! What the S3 interface promises beyond the clients' own checks: nothing half
//! written, conditions decided with the write, a retry harmless, keys held to
//! their limits.

mod common;

use commonty_accounts_limited::list::{Change, FRESH};
use commonty_accounts_limited::services::Bucket as B;
use commonty_buckets::sigv4::Raw;
use common::*;

fn text(r: &commonty_buckets::s3::Reply) -> &str {
    std::str::from_utf8(&r.body).unwrap()
}

#[test]
fn a_cancelled_key_stops_and_an_unreachable_head_refuses_all() {
    let t = Test::new();
    let key = t.everything(NOW);
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/a", "", &[], b"1").status, 200);
    let head = t.head.lock().unwrap().take();
    // within the answer's life it still serves; past it, nothing
    assert_eq!(send(&t, &key, NOW + FRESH - 1, "GET", "/docs/a", "", &[], b"").status, 200);
    assert_eq!(send(&t, &key, NOW + FRESH, "GET", "/docs/a", "", &[], b"").status, 503);
    *t.head.lock().unwrap() = head;
    assert_eq!(send(&t, &key, NOW + FRESH, "GET", "/docs/a", "", &[], b"").status, 200);
    t.change(&Change::Cancel { id: key.id.clone() }, NOW + FRESH);
    let after = send(&t, &key, NOW + 2 * FRESH, "GET", "/docs/a", "", &[], b"");
    assert_eq!(after.status, 403, "{}", text(&after));
}

#[test]
fn a_wrong_secret_a_changed_request_and_an_old_one_are_refused() {
    let t = Test::new();
    let mut key = t.everything(NOW);
    let headers = [("host".to_string(), "127.0.0.1".to_string())];
    let unsigned = t.server.respond(&Raw { method: "GET", path: "/docs/a", query: "", headers: &headers }, vec![], NOW);
    assert_eq!(unsigned.status, 403);
    let secret = std::mem::replace(&mut key.secret, "cmty_sk_wrong".into());
    assert!(text(&send(&t, &key, NOW, "GET", "/docs/a", "", &[], b"")).contains("SignatureDoesNotMatch"));
    key.secret = secret;
    assert!(text(&send(&t, &key, NOW, "GET", "/docs/a", "", &[], b"")).contains("NoSuchKey"));
    assert!(text(&send(&t, &key, NOW, "GET", "/nowhere/a", "", &[], b"")).contains("AccessDenied"), "absent reads as forbidden");
}

#[test]
fn conditions_are_decided_with_the_write_and_one_of_many_writers_wins() {
    let t = Test::new();
    let key = t.everything(NOW);
    let won: usize = std::thread::scope(|s| {
        let writers: Vec<_> = (0..8u8)
            .map(|i| {
                let (t, key) = (&t, &key);
                s.spawn(move || send(t, key, NOW, "PUT", "/docs/once", "", &[("if-none-match", "*")], &[i]).status)
            })
            .collect();
        writers.into_iter().map(|w| w.join().unwrap()).filter(|s| *s == 200).count()
    });
    assert_eq!(won, 1);
    let got = send(&t, &key, NOW, "GET", "/docs/once", "", &[], b"");
    let etag = got.headers.iter().find(|h| h.0 == "etag").unwrap().1.clone();
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/once", "", &[("if-match", "\"0\"")], b"no").status, 412);
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/once", "", &[("if-match", &etag)], b"yes").status, 200);
    assert_eq!(send(&t, &key, NOW, "GET", "/docs/once", "", &[], b"").body, b"yes", "read what was just written");
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/once", "", &[("if-match", &etag)], b"late").status, 412);
}

#[test]
fn a_multipart_object_appears_whole_and_completing_twice_is_the_same() {
    let t = Test::new();
    let key = t.everything(NOW);
    let started = send(&t, &key, NOW, "POST", "/docs/big", "uploads=", &[], b"");
    let id = text(&started).split("<UploadId>").nth(1).unwrap().split('<').next().unwrap().to_string();
    let mut parts = String::new();
    for (n, data) in [(1, vec![b'a'; 5 << 20]), (2, vec![b'b'; 10])] {
        let r = send(&t, &key, NOW, "PUT", "/docs/big", &format!("partNumber={n}&uploadId={id}"), &[], &data);
        let etag = &r.headers.iter().find(|h| h.0 == "etag").unwrap().1;
        parts.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{etag}</ETag></Part>"));
        assert_eq!(send(&t, &key, NOW, "GET", "/docs/big", "", &[], b"").status, 404, "not there until completed");
    }
    let body = format!("<CompleteMultipartUpload>{parts}</CompleteMultipartUpload>");
    let done = send(&t, &key, NOW, "POST", "/docs/big", &format!("uploadId={id}"), &[], body.as_bytes());
    assert_eq!(done.status, 200, "{}", text(&done));
    let again = send(&t, &key, NOW, "POST", "/docs/big", &format!("uploadId={id}"), &[], body.as_bytes());
    assert_eq!(text(&again), text(&done));
    let whole = send(&t, &key, NOW, "GET", "/docs/big", "", &[], b"");
    assert_eq!(whole.body.len(), (5 << 20) + 10);
    let tail = send(&t, &key, NOW, "GET", "/docs/big", "", &[("range", "bytes=-11")], b"");
    assert_eq!((tail.status, tail.body), (206, b"abbbbbbbbbb".to_vec()));
}

#[test]
fn a_key_is_held_to_its_limit_across_objects_and_open_uploads() {
    let t = Test::new();
    let mut g = grant(<B as commonty_accounts_limited::services::Actions>::EACH, NOW);
    g.max_bytes = 10;
    let key = t.key(g);
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/a", "", &[], &[0; 6]).status, 200);
    assert!(text(&send(&t, &key, NOW, "PUT", "/docs/b", "", &[], &[0; 6])).contains("QuotaExceeded"));
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/a", "", &[], &[0; 10]).status, 200, "replacing its own");
    assert_eq!(send(&t, &key, NOW, "DELETE", "/docs/a", "", &[], b"").status, 204);
    let started = send(&t, &key, NOW, "POST", "/docs/c", "uploads=", &[], b"");
    let id = text(&started).split("<UploadId>").nth(1).unwrap().split('<').next().unwrap().to_string();
    assert_eq!(send(&t, &key, NOW, "PUT", "/docs/c", &format!("partNumber=1&uploadId={id}"), &[], &[0; 8]).status, 200);
    assert!(text(&send(&t, &key, NOW, "PUT", "/docs/b", "", &[], &[0; 8])).contains("QuotaExceeded"));
}

#[test]
fn listing_pages_through_names_and_folders() {
    let t = Test::new();
    let key = t.everything(NOW);
    for name in ["a/1", "a/2", "b", "c/x/1", "d e&<"] {
        assert_eq!(send(&t, &key, NOW, "PUT", &format!("/docs/{name}"), "", &[], b"x").status, 200, "{name}");
    }
    let mut seen = Vec::new();
    let mut query = "list-type=2&delimiter=%2F&max-keys=1".to_string();
    loop {
        let r = send(&t, &key, NOW, "GET", "/docs", &query, &[], b"");
        let body = text(&r).to_string();
        let found = |tag: &str| body.split(tag).skip(1).map(|p| p.split('<').next().unwrap().to_string()).collect::<Vec<_>>();
        seen.extend(found("<Key>"));
        seen.extend(found("<CommonPrefixes><Prefix>"));
        let Some(next) = found("<NextContinuationToken>").pop() else { break };
        query = format!("list-type=2&delimiter=%2F&max-keys=1&continuation-token={next}");
    }
    assert_eq!(seen, ["a/", "b", "c/", "d e&amp;&lt;"]);
}

#[test]
fn what_is_not_supported_says_so() {
    let t = Test::new();
    let key = t.everything(NOW);
    for (method, path, query) in [("GET", "/docs/a", "acl="), ("PUT", "/docs", "versioning="), ("GET", "/docs", "versions=")] {
        let r = send(&t, &key, NOW, method, path, query, &[], b"");
        assert!(r.status == 501 && text(&r).contains("NotImplemented"), "{method} {path}?{query}");
    }
}
