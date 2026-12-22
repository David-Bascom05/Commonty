//! What commonty-mail-box promises: requests to the hold are signed so the
//! Worker can check them, each with a fresh nonce; a round keeps only sealed
//! messages, named by space, id and length, and acknowledges only what it
//! kept; what the hold says is bounded, and a member's budget and the box's
//! fill limit hold.

use commonty_mail::member::{hex, unhex};
use commonty_mail::sealed::{public_of, seal, Sealed};
use commonty_mail_box::*;
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::{verify, FileDeviceKey, KeySigner};
use serde_json::{json, Value};
use std::cell::RefCell;

#[derive(Default)]
struct OneHold {
    list: Value,
    head: Vec<u8>,
    pieces: Vec<Vec<u8>>,
    acks: RefCell<Vec<String>>,
}

impl Hold for OneHold {
    fn call(&self, op: &str, f: Value, _most: u64) -> Result<Answer, String> {
        match op {
            "list" => Ok(Answer::Json(self.list.clone())),
            "get" => {
                let part = f["part"].as_i64().ok_or("part")?;
                Ok(Answer::Bytes(if part < 0 {
                    self.head.clone()
                } else {
                    self.pieces[part as usize].clone()
                }))
            }
            "ack" => {
                self.acks
                    .borrow_mut()
                    .push(f["id"].as_str().unwrap_or_default().into());
                Ok(Answer::Json(json!({})))
            }
            _ => Err("no such op".into()),
        }
    }
}

fn hold_with(s: &Sealed) -> OneHold {
    OneHold {
        list: json!([{ "id": hex(&s.head.id), "pieces": s.pieces.len(), "size": 10 }]),
        head: s.head.encode(),
        pieces: s.pieces.clone(),
        ..Default::default()
    }
}

fn sealed() -> Sealed {
    seal(&public_of(&[1; 32]).unwrap(), 0, b"s", b"hello").unwrap()
}

#[test]
fn kept_mail_is_named_by_space_id_and_length() {
    assert_eq!(blob_name("ab", "0f", 12), "o/ab/mail/0f.12");
    assert!(blob_name("ab", "0f", 12).starts_with(&mail_prefix("ab")));
}

#[test]
fn a_signed_request_verifies_against_the_box_key() {
    let key = FileDeviceKey::from_secret([2; 32]);
    let out: Value = serde_json::from_str(&signed(&key, "list", json!({ "account": "a1" })).unwrap()).unwrap();
    assert_eq!(out["key"], hex(&key.public()));
    let message = out["message"].as_str().unwrap();
    let fields: Value = serde_json::from_str(message).unwrap();
    assert_eq!(fields["op"], "list");
    assert_eq!(fields["account"], "a1");
    assert!(fields["at"].as_u64().unwrap() > 0);
    let sig: [u8; 64] = unhex(out["sig"].as_str().unwrap()).unwrap().try_into().unwrap();
    assert!(verify(&key.public(), format!("{CONTEXT}{message}").as_bytes(), &sig));
    assert!(!verify(&key.public(), message.as_bytes(), &sig));
}

#[test]
fn no_two_signed_requests_share_a_nonce() {
    let key = FileDeviceKey::from_secret([3; 32]);
    let nonce = || {
        let out: Value = serde_json::from_str(&signed(&key, "ack", json!({})).unwrap()).unwrap();
        let m: Value = serde_json::from_str(out["message"].as_str().unwrap()).unwrap();
        m["nonce"].as_str().unwrap().to_string()
    };
    let a = nonce();
    assert_eq!(a.len(), 32);
    assert_ne!(a, nonce());
}

#[test]
fn a_round_keeps_a_sealed_message_then_acks_it() {
    let s = sealed();
    let hold = hold_with(&s);
    let store = MemStore::new(1 << 30);
    let r = round(&hold, "acct", "sp", &store, None).unwrap();
    assert_eq!((r.stored, r.acked, r.refused, r.over), (1, 1, 0, 0));
    let id = hex(&s.head.id);
    let name = blob_name("sp", &id, s.encode().len() as u64);
    assert_eq!(Sealed::decode(&store.get(&name).unwrap()).unwrap(), s);
    assert_eq!(*hold.acks.borrow(), vec![id]);

    // run again: already kept, acked again, not stored twice
    let again = round(&hold, "acct", "sp", &store, None).unwrap();
    assert_eq!((again.stored, again.acked), (0, 1));
    assert_eq!(store.list(&mail_prefix("sp")).unwrap().len(), 1);
}

#[test]
fn what_is_not_a_sealed_message_is_neither_kept_nor_acked() {
    let s = sealed();
    let mut bad_head = hold_with(&s);
    bad_head.head = b"not a head".to_vec();
    let mut bad_id = hold_with(&s);
    bad_id.list = json!([{ "id": "../../etc", "pieces": 1 }, { "id": hex(&s.head.id), "pieces": 0 }]);
    for hold in [bad_head, bad_id] {
        let store = MemStore::new(1 << 30);
        let r = round(&hold, "acct", "sp", &store, None).unwrap();
        assert_eq!(r.stored, 0);
        assert_eq!(r.acked, 0);
        assert!(r.refused >= 1);
        assert!(store.list("").unwrap().is_empty());
        assert!(hold.acks.borrow().is_empty());
    }
}

#[test]
fn an_answer_longer_than_it_can_be_keeps_nothing() {
    let s = sealed();
    let mut hold = hold_with(&s);
    hold.pieces[0] = vec![0; MOST_PART as usize + 1];
    let store = MemStore::new(1 << 30);
    let kept = round(&hold, "acct", "sp", &store, None).map(|r| r.stored).unwrap_or(0);
    assert_eq!(kept, 0);
    assert!(store.list("").unwrap().is_empty());
    assert!(hold.acks.borrow().is_empty());
}

#[test]
fn mail_over_the_budget_or_the_fill_limit_stays_in_the_hold() {
    let s = sealed();
    let hold = hold_with(&s);
    let store = MemStore::new(1 << 30);
    let r = round(&hold, "acct", "sp", &store, Some(5)).unwrap();
    assert_eq!((r.stored, r.acked, r.over), (0, 0, 1));

    let small = MemStore::new(100);
    assert!(admit(&small, 0, 80, None).unwrap());
    assert!(!admit(&small, 0, 91, None).unwrap());
    assert!(!admit(&small, 50, 10, Some(55)).unwrap());
    assert!(admit(&small, 50, 5, Some(55)).unwrap());
}
