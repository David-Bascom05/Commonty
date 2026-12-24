//! A server with one key, as the tests use it.
#![allow(dead_code)]

use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::list::{Auth, Change, Entry, Head, KeyList};
use commonty_accounts_limited::rules::{Grant, Reach, DEFAULT_LIFE};
use commonty_accounts_limited::services::{Bucket as B, Actions, Place};
use commonty_accounts_limited::token;
use commonty_buckets::s3::Server;
use commonty_buckets::sigv4::{encode, hash, signing_key, Raw};
use commonty_buckets::store::Memory;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

pub const DOCS: [u8; 32] = [7; 32];
pub const OTHER: [u8; 32] = [8; 32];
pub const NOW: u64 = 1_800_000_000;

pub fn grant(actions: &[B], made: u64) -> Grant {
    let mut actions: Vec<String> = actions.iter().map(|a| a.def().id.to_string()).collect();
    actions.sort();
    Grant {
        name: "test".into(),
        reach: vec![Reach { service: "bucket".into(), thing: DOCS, parts: vec!["*".into()] }],
        actions,
        level: Level::All,
        no_asking: false,
        made,
        ends: made + DEFAULT_LIFE,
        from: vec![],
        max_bytes: 1 << 30,
        job: None,
    }
}

pub struct Key {
    pub id: String,
    pub secret: String,
}

pub struct Test {
    pub server: Arc<Server>,
    pub store: Arc<Memory>,
    /// What the Worker would say the head is; None: it cannot be reached.
    pub head: Arc<Mutex<Option<Head>>>,
}

impl Test {
    pub fn new() -> Test {
        let head: Arc<Mutex<Option<Head>>> = Arc::default();
        let asked = head.clone();
        let buckets = BTreeMap::from([("docs".to_string(), DOCS), ("other".to_string(), OTHER)]);
        let store = Arc::new(Memory::default());
        let server = Server::new(store.clone(), buckets, Place::Device, move || *asked.lock().unwrap());
        Test { server: Arc::new(server), store, head }
    }

    pub fn change(&self, change: &Change, now: u64) {
        let mut keys = self.server.keys.write().unwrap();
        keys.list.apply(change, now).unwrap();
        *self.head.lock().unwrap() = Some(keys.list.head());
    }

    pub fn key(&self, grant: Grant) -> Key {
        let (id, secret) = (token::new_id().unwrap(), token::new_secret().unwrap());
        let made = grant.made;
        let entry = Entry { grant, auth: Auth::Secret { sealed: BTreeMap::new() } };
        self.change(&Change::Make { id: id.clone(), entry }, made);
        self.server.keys.write().unwrap().secrets.insert(id.clone(), secret.clone());
        Key { id, secret }
    }

    pub fn everything(&self, now: u64) -> Key {
        self.key(grant(B::EACH, now))
    }

    pub fn list(&self) -> KeyList {
        self.server.keys.read().unwrap().list.clone()
    }

    pub fn secrets(&self) -> HashMap<String, String> {
        self.server.keys.read().unwrap().secrets.clone()
    }
}

fn amz_date(t: u64) -> String {
    // the tests' days are all in January 2027
    assert!((1_798_761_600..1_801_440_000).contains(&t));
    let since = t - 1_798_761_600;
    let (d, s) = (since / 86400 + 1, since % 86400);
    format!("202701{d:02}T{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    let mut m = Hmac::<sha2::Sha256>::new_from_slice(key).unwrap();
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// A request signed as S3 clients sign, sent to the server.
#[allow(clippy::too_many_arguments)]
pub fn send(t: &Test, key: &Key, now: u64, method: &str, path: &str, query: &str, more: &[(&str, &str)], body: &[u8]) -> commonty_buckets::s3::Reply {
    signed(&t.server, key, now, method, path, query, more, body)
}

/// The same to any server.
#[allow(clippy::too_many_arguments)]
pub fn signed(server: &Server, key: &Key, now: u64, method: &str, path: &str, query: &str, more: &[(&str, &str)], body: &[u8]) -> commonty_buckets::s3::Reply {
    let date = amz_date(now);
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), "127.0.0.1".into()),
        ("x-amz-content-sha256".into(), hash(body)),
        ("x-amz-date".into(), date.clone()),
    ];
    headers.extend(more.iter().map(|(n, v)| (n.to_string(), v.to_string())));
    headers.sort();
    let names: Vec<&str> = headers.iter().map(|h| h.0.as_str()).collect();
    let signed = names.join(";");
    let canonical_headers: String = headers.iter().map(|(n, v)| format!("{n}:{v}\n")).collect();
    let mut pairs: Vec<(String, String)> = commonty_buckets::sigv4::query(query).unwrap()
        .iter().map(|(k, v)| (encode(k, false), encode(v, false))).collect();
    pairs.sort();
    let q: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let encoded = encode(path, true);
    let canonical = format!("{method}\n{encoded}\n{}\n{canonical_headers}\n{signed}\n{}", q.join("&"), hash(body));
    let scope = format!("{}/us-east-1/s3/aws4_request", &date[..8]);
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hash(canonical.as_bytes()));
    let signature = hex::encode(hmac(&signing_key(&key.secret, &date[..8], "us-east-1"), &to_sign));
    headers.push(("authorization".into(), format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}", key.id)));
    let raw = Raw { method, path: &encoded, query, headers: &headers };
    server.respond(&raw, body.to_vec(), now)
}
