//! The speed budgets one machine can hold (docs/design/buckets.md), with room
//! for a slow shared runner. The link's speed needs real boxes.

mod common;

use commonty_buckets::public::{File, List, Order, Public, Request};
use commonty_buckets::store::{Expect, Object, Store};
use common::*;
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MANY: usize = 100_000;

#[test]
fn a_thousand_small_files_are_written_and_one_page_of_many_is_listed() {
    let t = Test::new();
    let key = t.everything(NOW);
    let body = [7u8; 4096];
    let start = Instant::now();
    for i in 0..1_000 {
        let r = send(&t, &key, NOW, "PUT", &format!("/docs/small/{i}"), "", &[], &body);
        assert_eq!(r.status, 200);
    }
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());

    for i in 0..MANY {
        let object = Object {
            data: Arc::new(Vec::new()),
            etag: String::new(),
            modified: NOW,
            headers: BTreeMap::new(),
            writer: String::new(),
        };
        assert_eq!(t.store.put(&DOCS, &format!("many/{i:06}"), object, &Expect::Any), Ok(true));
    }
    let start = Instant::now();
    let r = send(&t, &key, NOW, "GET", "/docs", "list-type=2&prefix=many%2F", &[], b"");
    let took = start.elapsed();
    assert_eq!(String::from_utf8(r.body).unwrap().matches("<Contents>").count(), 1_000);
    assert!(took < Duration::from_millis(200), "{took:?}");
}

#[test]
fn the_first_byte_of_a_public_file_among_many_is_quick() {
    let member = SigningKey::from_bytes(&[1; 32]);
    let files = (0..MANY)
        .map(|i| (format!("f/{i:06}"), File { size: 0, etag: String::new(), modified: NOW, kind: String::new(), chunks: Vec::new() }))
        .collect();
    let signed = List { bucket: "b".into(), number: 1, listing: true, immutable: false, files }.sign(&member);
    let digest = signed.digest();
    let public = Public::new(Vec::new(), move |_| Some(Order { public: true, number: 1, digest, at: NOW }));
    public.add("h", member.verifying_key().to_bytes(), 0);
    assert!(public.take("h", &signed));
    for (path, query, budget) in [("/f/050000", "", 20), ("/", "list-type=2&continuation-token=f%2F050000", 200)] {
        let req = Request { method: "GET", host: "h", path, query, headers: &[], address: IpAddr::V4(Ipv4Addr::LOCALHOST) };
        let start = Instant::now();
        assert_eq!(public.serve(&req, NOW).status, 200);
        let took = start.elapsed();
        assert!(took < Duration::from_millis(budget), "{path}: {took:?}");
    }
}
