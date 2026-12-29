// A users service that answers anything at all: the client refuses it or
// reads it, and never panics. (What it makes of altered records is world.rs's
// lying service: random bytes seldom form one)
use commonty_accounts::transport::{Answer, Transport};
use commonty_accounts::Users;
use commonty_accounts_core::log::Key;
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRng, TestRunner};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const OWNER: Key = [1; 32];

// the answer given to everything asked, but the fleet's own name where the
// test says so, so that what comes after it is read too
#[derive(Clone)]
struct Says(Arc<Mutex<(Answer2, bool)>>, Arc<AtomicUsize>);
type Answer2 = (u16, Vec<u8>);

impl Transport for Says {
    fn call(&self, _: &str, path: &str, _: &[u8]) -> Result<Answer, String> {
        let (said, named) = self.0.lock().unwrap().clone();
        if named && path == "/v1/info" {
            let info = json!({ "owner": "01".repeat(32), "now": 1_800_000_000u64 });
            return Ok(Answer { status: 200, body: info.to_string().into_bytes() });
        }
        self.1.fetch_add(1, Ordering::Relaxed);
        Ok(Answer { status: said.0, body: said.1 })
    }
}

// values where the client looks for them, mostly of the wrong kind or size
fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        prop_oneof![Just(0u64), Just(1), Just(u64::MAX), any::<u64>()].prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        "[0-9a-f]{64}".prop_map(Value::from),
        "[0-9a-f]{128}".prop_map(Value::from),
        "[A-Za-z0-9+/=]{0,88}".prop_map(Value::from),
        ".{0,20}".prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map(field(), inner, 0..5).prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

fn field() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "records", "index", "at", "hash", "signed", "action", "signature", "by", "owner", "now", "head", "count",
        "body", "key", "gen", "keys", "month", "invites", "token", "changes", "record", "repos", "current", "seq",
    ])
    .prop_map(str::to_string)
}

fn answer() -> impl Strategy<Value = Answer2> {
    let status = prop_oneof![6 => Just(200u16), 1 => Just(403), 1 => Just(409), 1 => Just(503), 1 => any::<u16>()];
    let body = prop_oneof![
        1 => prop::collection::vec(any::<u8>(), 0..200),
        6 => prop::collection::btree_map(field(), value(), 0..6)
            .prop_map(|m| serde_json::to_vec(&m).unwrap()),
        1 => value().prop_map(|v| v.to_string().into_bytes()),
    ];
    (status, body)
}

#[test]
fn whatever_the_users_service_answers_the_client_stands() {
    let config = Config { cases: 1500, failure_persistence: None, ..Config::default() };
    let rng = TestRng::deterministic_rng(config.rng_algorithm);
    let me = SigningKey::from_bytes(&[5; 32]);
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    TestRunner::new_with_rng(config, rng)
        .run(&(answer(), any::<bool>()), |(said, named)| {
            let says = Says(Arc::new(Mutex::new((said, named))), asked.clone());
            let path = dir.path().join("users-log.jsonl");
            let u = Users::new(Box::new(says), OWNER, Vec::new()).kept_at(path).unwrap();
            u.set_names_key(Some(SigningKey::from_bytes(&[91; 32]).verifying_key().to_bytes()));
            let _ = u.info();
            let _ = u.state();
            let _ = u.display_state();
            let _ = u.mailbox_get(&"ab".repeat(16));
            let _ = u.mail_key(&[2; 32]);
            let _ = u.token_key(&commonty_accounts_worker::allowance::ALLOWANCE, 202612);
            let _ = u.open_invites(&[2; 32], &me, 1_800_000_000);
            let _ = u.tmdb_token(&[2; 32], &me, 1_800_000_000);
            let _ = u.git_current(&[2; 32], &me, &[3; 32]);
            let _ = u.guests_ledger(&[2; 32], &me);
            let _ = u.access_mine(&[2; 32], &me, 1_800_000_000);
            let _ = u.access_read(&[4; 32], &[2; 32], &me);
            Ok(())
        })
        .unwrap();
    assert!(asked.load(Ordering::Relaxed) >= 5000);
}
