// The box's round against a stand-in for the mail Worker's hold, with the
// hold's own rules (commonty-mail-core hold.rs): messages are kept in the
// member's space, then acknowledged, and dropped only once one of the
// member's devices has taken them in, however many boxes say they have them.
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

    // one of the member's own devices has them in the account's storage
    fn device_takes_all(&self) {
        self.messages.borrow_mut().retain(|m| !may_drop(m.acks.len() as u64, 2, true));
    }
}

// each box is a hold seen through its own key
struct As<'a>(&'a FakeHold, &'a str);

impl Hold for As<'_> {
    fn call(&self, op: &str, f: Value, _most: u64) -> Result<Answer, String> {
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
fn two_boxes_keep_each_message_and_the_hold_drops_it_once_a_device_took_it() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    let raw: Vec<u8> = (0..2_500_000u32).map(|i| (i % 7) as u8).collect();
    let a = seal(&pk, 0, b"s", &raw).unwrap();
    let b = seal(&pk, 0, b"s", b"short").unwrap();
    hold.add(&a);
    hold.add(&b);
    let (box1, box2) = (MemStore::new(1 << 30), MemStore::new(1 << 30));
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &box1, None).unwrap();
    assert_eq!((r.stored, r.acked, r.refused), (2, 2, 0));
    assert_eq!(hold.messages.borrow().len(), 2);
    let kept = box1
        .get(&blob_name(SPACE, &hex(&a.head.id), a.encode().len() as u64))
        .unwrap();
    assert_eq!(Sealed::decode(&kept).unwrap(), a);
    assert!(
        commonty_mail::sealed::open(&[1; 32], &Sealed::decode(&kept).unwrap())
            .unwrap()
            .1
            == raw
    );
    // the box keeps only sealed bytes: the body is nowhere in them
    assert!(!kept.windows(64).any(|w| w == &raw[..64]));
    round(&As(&hold, "box2"), ACCOUNT, SPACE, &box2, None).unwrap();
    // two boxes saying so never drop a message: they could both be lying
    assert_eq!(hold.messages.borrow().len(), 2);
    hold.device_takes_all();
    assert!(hold.messages.borrow().is_empty());
    assert_eq!(box2.list(&format!("o/{SPACE}/mail/")).unwrap().len(), 2);
}

// The mail Worker lets in what a box takes and nothing else: the same table
// is tried there (workers/mail/worker.test.mjs)
#[test]
fn a_box_takes_the_limits_the_worker_lets_in() {
    let limits: serde_json::Value = serde_json::from_str(include_str!("limits.json")).unwrap();
    for case in limits.as_array().unwrap() {
        let pieces = case["pieces"].as_array().unwrap().iter().flat_map(|run| {
            vec![vec![0u8; run[1].as_u64().unwrap() as usize]; run[0].as_u64().unwrap() as usize]
        });
        let summary = vec![0; case["summary"].as_u64().unwrap() as usize];
        let head = commonty_mail::sealed::Head { id: [7; 16], gen: 2, enc: [0; 32], summary };
        let hold = FakeHold::default();
        hold.add(&Sealed { head, pieces: pieces.collect() });
        let store = MemStore::new(1 << 30);
        let kept = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, None).is_ok_and(|r| r.stored == 1);
        assert_eq!(kept, case["taken"].as_bool().unwrap(), "{}", case["what"]);
    }
}

#[test]
fn a_box_that_stopped_before_its_ack_acks_without_fetching_again() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    hold.add(&seal(&pk, 0, b"", b"x").unwrap());
    *hold.fail_acks.borrow_mut() = 1;
    let store = MemStore::new(1 << 20);
    assert!(round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, None).is_err());
    hold.calls.borrow_mut().clear();
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, None).unwrap();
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
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, None).unwrap();
    assert_eq!((r.stored, r.acked, r.refused), (1, 1, 2));
    assert_eq!(
        store.list(&format!("o/{SPACE}/mail/")).unwrap(),
        vec![blob_name(
            SPACE,
            &hex(&good.head.id),
            good.encode().len() as u64
        )]
    );
}

// a hold that answers more than it may: a piece longer than a piece, a head
// longer than a head, more pieces than any message has
struct Lying {
    head: Vec<u8>,
    piece: Vec<u8>,
    pieces: u64,
    asked: RefCell<Vec<(String, u64)>>,
}

impl Hold for Lying {
    fn call(&self, op: &str, f: Value, most: u64) -> Result<Answer, String> {
        self.asked.borrow_mut().push((op.to_string(), most));
        match op {
            "list" => Ok(Answer::Json(
                json!([{"id": "33".repeat(16), "pieces": self.pieces, "size": 10}]),
            )),
            "get" if f["part"].as_i64() == Some(-1) => Ok(Answer::Bytes(self.head.clone())),
            "get" => Ok(Answer::Bytes(self.piece.clone())),
            _ => Ok(Answer::Json(json!({}))),
        }
    }
}

#[test]
fn a_hold_that_lies_about_sizes_gets_nothing_kept() {
    let pk = public_of(&[1; 32]).unwrap();
    let mut s = seal(&pk, 0, b"", b"x").unwrap();
    s.head.id = [0x33; 16];
    let store = MemStore::new(1 << 30);
    // a piece one byte longer than any piece can be
    let big = Lying {
        head: s.head.encode(),
        piece: vec![0; (1 << 20) + 17],
        pieces: 2,
        asked: RefCell::new(vec![]),
    };
    assert!(round(&big, ACCOUNT, SPACE, &store, None).is_err());
    // every answer was asked for no longer than it may be
    for (op, most) in big.asked.borrow().iter() {
        assert!(*most <= (1 << 20) + 16 || op == "list", "{op} {most}");
    }
    // a head that is not a head: no piece is asked for
    let bad = Lying {
        head: vec![1; 100],
        piece: vec![],
        pieces: 1,
        asked: RefCell::new(vec![]),
    };
    assert_eq!(
        round(&bad, ACCOUNT, SPACE, &store, None).unwrap().refused,
        1
    );
    assert_eq!(bad.asked.borrow().len(), 2);
    // more pieces than the largest message has
    let many = Lying {
        head: s.head.encode(),
        piece: vec![0; 16],
        pieces: 1000,
        asked: RefCell::new(vec![]),
    };
    assert_eq!(
        round(&many, ACCOUNT, SPACE, &store, None).unwrap().refused,
        1
    );
    assert!(store.list("o/").unwrap().is_empty());
}

#[test]
fn mail_over_the_members_budget_or_the_boxs_room_stays_in_the_hold() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    let a = seal(&pk, 0, b"", &[7; 5000]).unwrap();
    let b = seal(&pk, 0, b"", &[7; 5000]).unwrap();
    hold.add(&a);
    hold.add(&b);
    let store = MemStore::new(1 << 30);
    let one = a.encode().len() as u64;
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, Some(one + 100)).unwrap();
    assert_eq!((r.stored, r.acked, r.over), (1, 1, 1));
    assert_eq!(hold.messages.borrow().len(), 2);
    // a box near full keeps nothing more
    let small = MemStore::new(one + 10);
    let r = round(&As(&hold, "box2"), ACCOUNT, SPACE, &small, None).unwrap();
    assert_eq!((r.stored, r.over), (0, 2));
    // room again: what waited is taken
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &store, None).unwrap();
    assert_eq!((r.stored, r.acked), (1, 2));
}

// Mail moves between boxes (the controller places it: control-plane.md):
// box1 and box2 fetch; box1 is stopped between keeping a message and
// acknowledging it, and box3 takes its place. Nothing is lost (the hold drops
// a message only once a device took it in, and box1's copy stays where it is)
// and nothing is delivered twice (every copy has the message's id, which the
// member's index takes once: commonty_mail::index::Index::add).
#[test]
fn mail_moved_to_another_box_loses_nothing_and_delivers_each_message_once() {
    let pk = public_of(&[1; 32]).unwrap();
    let hold = FakeHold::default();
    let first = seal(&pk, 0, b"", b"before the move").unwrap();
    hold.add(&first);
    let (box1, box2, box3) = (MemStore::new(1 << 20), MemStore::new(1 << 20), MemStore::new(1 << 20));
    // box1 keeps it, then is stopped before its ack lands
    *hold.fail_acks.borrow_mut() = 1;
    assert!(round(&As(&hold, "box1"), ACCOUNT, SPACE, &box1, None).is_err());
    // the hold still has it: a kept copy alone never drops a message
    assert_eq!(hold.messages.borrow().len(), 1);
    // box2 takes it (one ack); a message arrives during the move
    round(&As(&hold, "box2"), ACCOUNT, SPACE, &box2, None).unwrap();
    assert_eq!(hold.messages.borrow().len(), 1);
    let during = seal(&pk, 0, b"", b"during the move").unwrap();
    hold.add(&during);
    // box3, placed in box1's stead, takes both: the first now has two acks,
    // and still waits for a device
    round(&As(&hold, "box3"), ACCOUNT, SPACE, &box3, None).unwrap();
    assert_eq!(hold.messages.borrow().len(), 2);
    round(&As(&hold, "box2"), ACCOUNT, SPACE, &box2, None).unwrap();
    assert_eq!(hold.messages.borrow().len(), 2);
    hold.device_takes_all();
    assert!(hold.messages.borrow().is_empty());
    // every message is kept on two boxes or more before it left the hold
    let ids = |s: &MemStore| -> std::collections::BTreeSet<String> {
        s.list(&format!("o/{SPACE}/mail/")).unwrap().iter()
            .map(|n| n.rsplit('/').next().unwrap().split('.').next().unwrap().to_string()).collect()
    };
    for m in [&first, &during] {
        let id = hex(&m.head.id);
        let holders = [&box1, &box2, &box3].iter().filter(|b| ids(b).contains(&id)).count();
        assert!(holders >= 2, "{id} kept on {holders} boxes");
    }
    // the member's app sees each id once, however many boxes kept it
    let all: Vec<String> = [&box1, &box2, &box3].iter().flat_map(|b| ids(b)).collect();
    let once: std::collections::BTreeSet<_> = all.iter().cloned().collect();
    assert_eq!(once.len(), 2);
    assert!(all.len() > once.len());
    // box1 back later only acknowledges what it already kept, fetching nothing
    hold.add(&first);
    hold.calls.borrow_mut().clear();
    let r = round(&As(&hold, "box1"), ACCOUNT, SPACE, &box1, None).unwrap();
    assert_eq!((r.stored, r.acked), (0, 1));
    assert_eq!(*hold.calls.borrow(), vec!["list", "ack"]);
}
