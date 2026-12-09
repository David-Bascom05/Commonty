use commonty_git_core::visibility::{may_publish, next, order_first, Head, Newest, Refused};
use proptest::prelude::*;

fn h(index: u64, seq: u64, meta: u8, public: bool) -> Head {
    Head { index, seq, meta: [meta; 32], public, prev: [0; 32] }
}

#[test]
fn the_chain_only_goes_forward() {
    let first = next(None, 1, &[1; 32], false, &[0; 32]).unwrap();
    assert_eq!(first, h(1, 1, 1, false));
    // the same record again is a retry
    assert_eq!(next(Some(&first), 1, &[1; 32], false, &[9; 32]), Ok(first));
    // another record at that number, or below it, is behind
    assert_eq!(next(Some(&first), 1, &[2; 32], true, &[9; 32]), Err(Refused::Behind));
    assert_eq!(next(Some(&h(1, 5, 1, false)), 3, &[2; 32], true, &[9; 32]), Err(Refused::Behind));
    let second = next(Some(&first), 4, &[2; 32], true, &[9; 32]).unwrap();
    assert_eq!((second.index, second.seq, second.public, second.prev), (2, 4, true, [9; 32]));
}

#[test]
fn clear_writes_need_the_ordered_record_to_be_the_device_s_and_public() {
    let n = |seq, id: u8, public| Newest { seq, id: [id; 32], public };
    let public = h(3, 7, 4, true);
    // one box away changes nothing: no whole view needed
    assert_eq!(may_publish(Some(&public), Some(&n(7, 4, true)), 7, false), Ok(()));
    // the device missed a record (going private, say)
    assert_eq!(may_publish(Some(&h(4, 8, 5, false)), Some(&n(7, 4, true)), 7, false), Err(Refused::NotCurrent));
    // or holds one the Worker never ordered
    assert_eq!(may_publish(Some(&public), Some(&n(8, 6, true)), 7, true), Err(Refused::NotCurrent));
    assert_eq!(may_publish(Some(&h(3, 7, 4, false)), Some(&n(7, 4, false)), 7, true), Err(Refused::Private));
    assert_eq!(may_publish(Some(&public), Some(&n(7, 4, true)), 9, true), Err(Refused::Older));
    // no ordered record: as before, every box answering
    assert_eq!(may_publish(None, Some(&n(2, 1, true)), 0, false), Err(Refused::Unordered));
    assert_eq!(may_publish(None, Some(&n(2, 1, true)), 0, true), Ok(()));
    assert_eq!(may_publish(None, Some(&n(2, 1, false)), 0, true), Err(Refused::Private));
}

#[derive(Clone, Copy, Debug)]
struct Rec {
    seq: u64,
    id: u8,
    public: bool,
}

fn newest(rs: &[Rec]) -> Option<Rec> {
    rs.iter().copied().max_by_key(|r| (r.seq, r.id))
}

#[derive(Clone, Debug)]
enum Op {
    // a device makes a record (a description, going public or private) from
    // what it sees: everything, or the records `mask` picks
    Record { whole: bool, mask: u64, public: bool, id: u8 },
    // a device tries to write in the clear from what it sees
    Publish { whole: bool, mask: u64 },
    // a device sees everything and orders what is not ordered yet
    Migrate,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (any::<bool>(), any::<u64>(), any::<bool>(), any::<u8>()).prop_map(|(whole, mask, public, id)| Op::Record { whole, mask, public, id }),
        (any::<bool>(), any::<u64>()).prop_map(|(whole, mask)| Op::Publish { whole, mask }),
        Just(Op::Migrate),
    ]
}

fn seen_by(all: &[Rec], whole: bool, mask: u64) -> Vec<Rec> {
    all.iter().enumerate().filter(|(i, _)| whole || mask >> (i % 64) & 1 == 1).map(|(_, r)| *r).collect()
}

proptest! {
    // Whatever records devices made before ordering (each from a view of its
    // own), whatever views devices later have, a device that may write in
    // the clear does so only while the repository's newest record of all
    // says public (proofs/model/Git/Lfs.lean, plainOrdered).
    #[test]
    fn nothing_in_the_clear_while_private(legacy in prop::collection::vec((any::<bool>(), any::<u8>()), 0..6), ops in prop::collection::vec(op(), 1..40)) {
        let mut all: Vec<Rec> = Vec::new();
        for (i, (public, id)) in legacy.iter().enumerate() {
            all.push(Rec { seq: i as u64 / 2 + 1, id: *id, public: *public });
        }
        let mut head: Option<Head> = None;
        let mut migrated = false;
        for o in ops {
            match o {
                Op::Record { whole, mask, public, id } => {
                    let view = seen_by(&all, whole, mask);
                    let seq = newest(&view).map_or(0, |r| r.seq).max(head.map_or(0, |h| h.seq)) + 1;
                    let r = Rec { seq, id, public };
                    match head {
                        Some(hd) => head = Some(next(Some(&hd), seq, &[id; 32], public, &[0; 32]).unwrap()),
                        None if order_first(migrated, whole) => head = Some(next(None, seq, &[id; 32], public, &[0; 32]).unwrap()),
                        // unordered: a public one needs the whole view
                        None if public && !whole => continue,
                        None => {}
                    }
                    all.push(r);
                }
                Op::Publish { whole, mask } => {
                    let view = seen_by(&all, whole, mask);
                    let n = newest(&view).map(|r| Newest { seq: r.seq, id: [r.id; 32], public: r.public });
                    if may_publish(head.as_ref(), n.as_ref(), 0, whole).is_ok() {
                        let truth = newest(&all).unwrap();
                        prop_assert!(truth.public, "wrote in the clear while the newest record says private: {all:?} {head:?}");
                        // the first clear write on a whole view orders its record
                        if head.is_none() {
                            let n = n.unwrap();
                            head = Some(next(None, n.seq, &n.id, n.public, &[0; 32]).unwrap());
                        }
                    }
                }
                Op::Migrate => {
                    if head.is_none() {
                        if let Some(n) = newest(&all) {
                            head = Some(next(None, n.seq, &[n.id; 32], n.public, &[0; 32]).unwrap());
                        }
                    }
                    migrated = true;
                }
            }
        }
    }
}
