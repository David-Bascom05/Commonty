//! A key that asks first: nothing risky happens without a yes, silence is no.

mod common;

use common::{signed, Key};
use commonty_accounts_limited::asks::ASK_LASTS;
use commonty_accounts_limited::rules::DEFAULT_LIFE;
use commonty_accounts_limited::store::Store;
use commonty_buckets::asking::YES_LASTS;
use commonty_buckets::local::{Keep, Local, Made, May};
use commonty_buckets::store::Memory;
use std::sync::{Arc, Mutex};

const NOW: u64 = 1_800_000_000;

#[derive(Default)]
struct Held(Mutex<Option<Vec<u8>>>);

impl Keep for Held {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, state: &[u8]) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(state.to_vec());
        Ok(())
    }
}

fn run(local: &Local, key: &Made, at: u64, method: &str, path: &str, body: &[u8]) -> (u16, String) {
    let key = Key { id: key.id.clone(), secret: key.secret.clone() };
    let reply = signed(&local.server, &key, at, method, path, "", &[], body);
    (reply.status, String::from_utf8_lossy(&reply.body).into_owned())
}

fn set() -> (Local, Made) {
    let local = Local::open(Arc::new(Memory::default()), Box::new(Held::default()), Arc::new(Store::open(Box::new(Held::default())).unwrap())).unwrap();
    local.add_bucket("docs", [1; 32]).unwrap();
    let key = local.make_asking_key("sync", "docs", "", May::Everything, DEFAULT_LIFE, 1 << 20, NOW).unwrap();
    assert_eq!(run(&local, &key, NOW, "PUT", "/docs/a", b"one").0, 200, "adding asks nothing");
    assert_eq!(run(&local, &key, NOW, "PUT", "/docs/b", b"one").0, 200);
    assert!(local.waiting(NOW).is_empty() && local.keys()[0].asks);
    (local, key)
}

fn still(local: &Local, key: &Made, at: u64, name: &str) -> bool {
    run(local, key, at, "GET", name, b"").0 == 200
}

#[test]
fn a_delete_waits_for_a_yes_which_holds_for_a_while() {
    let (local, key) = set();
    let (status, said) = run(&local, &key, NOW, "DELETE", "/docs/a", b"");
    assert_eq!(status, 503, "{said}");
    assert!(said.contains("SlowDown") && said.contains("Waiting for your answer"), "{said}");
    assert!(still(&local, &key, NOW, "/docs/a"));
    let asked = local.waiting(NOW);
    assert_eq!((asked.len(), asked[0].what.as_str()), (1, "Delete files in docs, starting with a"));
    // the program trying again puts no second question
    assert_eq!(run(&local, &key, NOW + 1, "DELETE", "/docs/a", b"").0, 503);
    assert_eq!(local.waiting(NOW + 1).len(), 1);
    assert!(local.answer(asked[0].id, true, NOW + 2));
    assert!(!local.answer(asked[0].id, false, NOW + 2), "answered once");
    assert_eq!(run(&local, &key, NOW + 3, "DELETE", "/docs/a", b"").0, 204);
    assert_eq!(run(&local, &key, NOW + 4, "DELETE", "/docs/b", b"").0, 204, "the same step in the same bucket");
    // replacing is another step, and the yes runs out
    assert_eq!(run(&local, &key, NOW + 5, "PUT", "/docs/c", b"one").0, 200);
    assert_eq!(run(&local, &key, NOW + 6, "PUT", "/docs/c", b"two").0, 503);
    assert_eq!(run(&local, &key, NOW + 3 + YES_LASTS, "DELETE", "/docs/c", b"").0, 503);
}

#[test]
fn a_no_and_silence_both_refuse() {
    let (local, key) = set();
    assert_eq!(run(&local, &key, NOW, "DELETE", "/docs/a", b"").0, 503);
    assert!(local.answer(local.waiting(NOW)[0].id, false, NOW));
    let (status, said) = run(&local, &key, NOW + 1, "DELETE", "/docs/a", b"");
    assert!(status == 403 && said.contains("You did not allow it"), "{status} {said}");
    assert!(still(&local, &key, NOW + 1, "/docs/a"));
    // unanswered for a day
    assert_eq!(run(&local, &key, NOW + 100, "DELETE", "/docs/a", b"").0, 503);
    let id = local.waiting(NOW + 100)[0].id;
    let late = NOW + 100 + ASK_LASTS;
    assert!(local.waiting(late).is_empty() && !local.answer(id, true, late));
    assert_eq!(run(&local, &key, late, "DELETE", "/docs/a", b"").0, 403);
    assert!(still(&local, &key, late, "/docs/a"));
}

#[test]
fn a_stopped_key_takes_its_question_with_it() {
    let (local, key) = set();
    assert_eq!(run(&local, &key, NOW, "DELETE", "/docs/a", b"").0, 503);
    let id = local.waiting(NOW)[0].id;
    local.stop_key(&key.id, NOW).unwrap();
    assert!(local.waiting(NOW).is_empty() && !local.answer(id, true, NOW));
    assert_eq!(run(&local, &key, NOW, "DELETE", "/docs/a", b"").0, 403);
}
