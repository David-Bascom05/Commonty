//! What a team's change log promises (store.rs's Log), asked of it through
//! the interface alone: whatever keeps the changes (the in-memory log now,
//! Records later) must pass these without a screen or a rule above it
//! changing
use commonty_projects::store::{Change, Entity, Inserted, Key, Log, MemoryLog, Stamp};
use serde_json::json;

fn change(lamport: u64, peer: u64, value: &str) -> Change {
    Change {
        stamp: Stamp { lamport, peer },
        author: "ann".into(),
        device: "ann-d".into(),
        at: 1_766_200_000,
        position: 0,
        key: Key::new(Entity::Issue, "i1", "title"),
        value: json!(value),
    }
}

fn each_log() -> Vec<Box<dyn Log>> {
    vec![Box::new(MemoryLog::default())]
}

#[test]
fn a_change_is_kept_once_and_found_by_its_stamp() {
    for mut log in each_log() {
        let c = change(1, 7, "a");
        assert!(matches!(log.insert(c.clone()), Inserted::New(0)));
        assert!(matches!(log.insert(c.clone()), Inserted::Known));
        assert_eq!(log.changes().len(), 1);
        assert_eq!(log.find(c.stamp), Some(&c));
        assert_eq!(log.find(Stamp { lamport: 2, peer: 7 }), None);
    }
}

#[test]
fn changes_come_back_in_the_order_they_were_taken() {
    for mut log in each_log() {
        for (i, l) in [5u64, 2, 9].into_iter().enumerate() {
            assert!(matches!(log.insert(change(l, 1, "x")), Inserted::New(n) if n == i));
        }
        let got: Vec<u64> = log.changes().iter().map(|c| c.stamp.lamport).collect();
        assert_eq!(got, vec![5, 2, 9]);
    }
}

#[test]
fn two_changes_under_one_stamp_leave_the_same_one_in_any_order() {
    let (a, b) = (change(3, 1, "a"), change(3, 1, "b"));
    let kept = |first: &Change, second: &Change| {
        let mut log = MemoryLog::default();
        log.insert(first.clone());
        log.insert(second.clone());
        assert_eq!(log.changes().len(), 1);
        log.changes()[0].clone()
    };
    assert_eq!(kept(&a, &b), kept(&b, &a));
}
