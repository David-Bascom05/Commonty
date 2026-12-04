// The box's round against a stand-in for the mail Worker's hold, with the
// hold's own rules (commonty-mail-core hold.rs): messages are kept in the
// member's space, then acknowledged, and dropped once two boxes have them.
use commonty_mail::member::hex;
use commonty_mail::sealed::{public_of, seal, Sealed};
use commonty_mail_box::{blob_name, round, Answer, Hold};
use commonty_mail_core::hold::may_drop;
use commonty_storage::boxes::{MemStore, PieceStore};
use serde_json::{json, Value};
use std::cell::RefCell;

struct Waiting {
    id: String,
    head: Vec<u8>,
    pieces: Vec<Vec<u8>>,
    acks: Vec<String>,
}

#[derive(Default)]
struct FakeHold {
    messages: RefCell<Vec<Waiting>>,
    fail_acks: RefCell<u32>,
    calls: RefCell<Vec<String>>,
}

impl FakeHold {
    fn add(&self, s: &Sealed) {
        self.messages.borrow_mut().push(Waiting {
            id: hex(&s.head.id),
            head: s.head.encode(),
            pieces: s.pieces.clone(),
            acks: vec![],
        });
    }
}

// each box is a hold seen through its own key
struct As<'a>(&'a FakeHold, &'a str);

impl Hold for As<'_> {
    fn call(&self, op: &str, f: Value) -> Result<Answer, String> {
        let h = self.0;
        h.calls.borrow_mut().push(op.to_string());
        let mut ms = h.messages.borrow_mut();
        let find = |ms: &Vec<Waiting>| {
            ms.iter()
                .position(|m| m.id == f["id"].as_str().unwrap_or_default())
        };
        match op {
            "list" => Ok(Answer::Json(json!(ms
                .iter()
                .map(|m| json!({"id": m.id, "pieces": m.pieces.len()}))
                .collect::<Vec<_>>()))),
            "get" => {
                let m = &ms[find(&ms).ok_or("no such message")?];
                let part = f["part"].as_i64().unwrap();
                Ok(Answer::Bytes(if part < 0 {
                    m.head.clone()
                } else {
                    m.pieces[part as usize].clone()
                }))
            }
            "ack" => {
                if *h.fail_acks.borrow() > 0 {
                    *h.fail_acks.borrow_mut() -= 1;
                    return Err("ack: HTTP 500".into());
                }
                let i = find(&ms).ok_or("no such message")?;
                if !ms[i].acks.contains(&self.1.to_string()) {
                    ms[i].acks.push(self.1.to_string());
                }
                if may_drop(ms[i].acks.len() as u64, 2, false) {
                    ms.remove(i);
                }
                Ok(Answer::Json(json!({})))
            }
            _ => Err("no such op".into()),
        }
    }
}

const ACCOUNT: &str = "aa";
const SPACE: &str = "bbbb";

#[test]
fn two_boxes_keep_each_message_then_the_hold_drops_it() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    let raw: Vec<u8> = (0..2_500_000u32).map(|i| (i % 7) as u8).collect();
    let a = seal(&pk, 0, b"s", &raw).unwrap();
    let b = seal(&pk, 0, b"s", b"short").unwrap();
    hold.add(&a);
    hold.add(&b);
    let (box1, box2) = (MemStore::new(1 << 30), MemStore::new(1 << 30));
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &box1).unwrap();
    assert_eq!((r.stored, r.acked, r.refused), (2, 2, 0));
    assert_eq!(hold.messages.borrow().len(), 2);
    let kept = box1.get(&blob_name(SPACE, &hex(&a.head.id))).unwrap();
    assert_eq!(Sealed::decode(&kept).unwrap(), a);
    assert!(
        commonty_mail::sealed::open(&[1; 32], &Sealed::decode(&kept).unwrap())
            .unwrap()
            .1
            == raw
    );
    // the box keeps only sealed bytes: the body is nowhere in them
    assert!(!kept.windows(64).any(|w| w == &raw[..64]));
    round(&As(&hold, "box2"), ACCOUNT, SPACE, &box2).unwrap();
    assert!(hold.messages.borrow().is_empty());
    assert_eq!(box2.list(&format!("o/{SPACE}/mail/")).unwrap().len(), 2);
}

#[test]
fn a_box_that_stopped_before_its_ack_acks_without_fetching_again() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    hold.add(&seal(&pk, 0, b"", b"x").unwrap());
    *hold.fail_acks.borrow_mut() = 1;
    let store = MemStore::new(1 << 20);
    assert!(round(&As(&hold, "box1"), ACCOUNT, SPACE, &store).is_err());
    hold.calls.borrow_mut().clear();
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store).unwrap();
    assert_eq!((r.stored, r.acked), (0, 1));
    assert_eq!(*hold.calls.borrow(), vec!["list", "ack"]);
}

#[test]
fn what_is_not_a_sealed_message_is_left_in_the_hold() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    let good = seal(&pk, 0, b"", b"x").unwrap();
    hold.add(&good);
    {
        let mut ms = hold.messages.borrow_mut();
        // plain bytes where the head should be, and a head for another id
        ms.push(Waiting {
            id: "11".repeat(16),
            head: b"From: x\r\n\r\nhello".to_vec(),
            pieces: vec![b"hello".to_vec()],
            acks: vec![],
        });
        ms.push(Waiting {
            id: "22".repeat(16),
            head: good.head.encode(),
            pieces: good.pieces.clone(),
            acks: vec![],
        });
    }
    let store = MemStore::new(1 << 20);
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store).unwrap();
    assert_eq!((r.stored, r.acked, r.refused), (1, 1, 2));
    assert_eq!(
        store.list(&format!("o/{SPACE}/mail/")).unwrap(),
        vec![blob_name(SPACE, &hex(&good.head.id))]
    );
}
