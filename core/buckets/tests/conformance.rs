//! Every bucket action goes through the key check: the limited keys'
//! conformance kit run on the real handler.

use commonty_accounts_limited::check::Checker;
use commonty_accounts_limited::services::Bucket;
use commonty_accounts_limited::testing::{conformance, Trial, OTHER, THING};
use commonty_buckets::s3::{Ctx, Request, Server};
use commonty_buckets::store::{Expect, Memory, Object, Store};
use std::collections::BTreeMap;
use std::sync::Arc;

fn serve(t: &Trial<Bucket>) -> bool {
    let store = Arc::new(Memory::default());
    let (name, other) = (if t.thing == THING { "docs" } else { "other" }, t.thing);
    // what is replaced, read or deleted is there; what is added is not
    if !matches!(t.action, Bucket::Add) {
        let object = Object {
            data: Arc::new(b"old".to_vec()),
            etag: "x".into(),
            modified: 0,
            headers: BTreeMap::new(),
            writer: "someone".into(),
        };
        assert_eq!(store.put(&other, t.part, object, &Expect::Any), Ok(true));
    }
    let buckets = BTreeMap::from([("docs".to_string(), THING), ("other".to_string(), OTHER)]);
    let server = Server::new(store.clone(), buckets, t.place, || None);
    let checker = Checker { place: t.place, list: t.list, seen: t.seen, space: None };
    let ctx = Ctx { checker, maker: t.maker, time: t.time, key: t.key };
    let listing = [("list-type".to_string(), "2".to_string()), ("prefix".to_string(), t.part.to_string())];
    let (method, key, query): (&str, &str, &[(String, String)]) = match t.action {
        Bucket::Find => ("HEAD", "", &[]),
        Bucket::List => ("GET", "", &listing),
        Bucket::Read => ("GET", t.part, &[]),
        Bucket::Add | Bucket::Overwrite => ("PUT", t.part, &[]),
        Bucket::Delete => ("DELETE", t.part, &[]),
    };
    let request = Request { method, bucket: name, name: key, query, headers: &[], body: b"new".to_vec() };
    let done = server.handle(&ctx, request).is_ok_and(|r| r.status < 300);
    // a refused change changed nothing
    if !done && !matches!(t.action, Bucket::Add) {
        assert_eq!(store.get(&other, t.part).unwrap().map(|o| o.data.to_vec()), Some(b"old".to_vec()));
    }
    done
}

#[test]
fn every_bucket_action_is_checked() {
    conformance::<Bucket>(serve);
}
