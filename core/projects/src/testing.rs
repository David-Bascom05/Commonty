//! What a team's change log promises (store.rs's `Log`), asked of it through
//! the interface alone: whatever keeps the changes must pass these without a
//! screen or a rule above it changing. `open` gives the log of one team on
//! one device: empty at first, asked again as a restart would
use crate::store::{Change, Entity, Inserted, Key, Log, Stamp};
use serde_json::json;

/// A change of `peer`'s: the device whose log it is, or another
pub fn change(lamport: u64, peer: u64, value: &str) -> Change {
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

pub fn a_change_is_kept_once_and_found_by_its_stamp(mut log: Box<dyn Log>, me: u64) {
    let c = change(1, me, "a");
    assert!(matches!(log.insert(c.clone()), Inserted::New(0)));
    assert!(matches!(log.insert(c.clone()), Inserted::Known));
    assert_eq!(log.changes().len(), 1);
    assert_eq!(log.find(c.stamp), Some(&c));
    assert_eq!(log.find(Stamp { lamport: 2, peer: me }), None);
}

pub fn changes_come_back_in_the_order_they_were_taken(mut log: Box<dyn Log>, me: u64) {
    for (i, l) in [5u64, 2, 9].into_iter().enumerate() {
        assert!(matches!(log.insert(change(l, me, "x")), Inserted::New(n) if n == i));
    }
    let got: Vec<u64> = log.changes().iter().map(|c| c.stamp.lamport).collect();
    assert_eq!(got, vec![5, 2, 9]);
}

pub fn two_changes_under_one_stamp_leave_the_same_one_in_any_order(mut open: impl FnMut() -> Box<dyn Log>) {
    let (a, b) = (change(3, 1, "a"), change(3, 1, "b"));
    let mut kept = |first: &Change, second: &Change| {
        let mut log = open();
        log.insert(first.clone());
        log.insert(second.clone());
        assert_eq!(log.changes().len(), 1);
        log.changes()[0].clone()
    };
    assert_eq!(kept(&a, &b), kept(&b, &a));
}

/// For a log that outlives the program: what was written here and kept is
/// there again, each change once
pub fn what_is_kept_is_there_again(mut open: impl FnMut() -> Box<dyn Log>, me: u64) {
    let mut wrote = vec![];
    for round in 0..3u64 {
        let mut log = open();
        assert_eq!(log.changes(), wrote, "round {round}");
        for l in 1..=2 {
            let c = change(round * 10 + l, me, "kept");
            log.insert(c.clone());
            log.keep().unwrap();
            wrote.push(c);
        }
    }
    assert_eq!(open().changes(), wrote);
}
