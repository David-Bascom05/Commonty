//! Found by `mixed.rs` with real v0.46 and app-v0.12 programs, and the same
//! today: two conflict copies from one device are listed under one name, so
//! only one of them opens by it.
use commonty_storage::boxes::MemStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::sync::Arc;

#[test]
fn two_conflict_copies_from_one_device_share_a_name() {
    let t = tempfile::tempdir().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
    let rec = |i: usize| BoxRec { place: i as u64 + 1, path: format!("mem:{}", i + 1), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") };
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            let r = rec(i);
            c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
        }
    };
    let (mut a, _) = Client::init(&t.path().join("a"), "a").unwrap();
    attach(&mut a);
    a.sync().unwrap();
    let code = request_join(&t.path().join("b"), "b", boxes[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut b, _) = finish_join(&t.path().join("b"), boxes[0].clone()).unwrap();
    attach(&mut b);
    b.sync().unwrap();
    // both save the same name without seeing each other, twice over
    for (now, round) in [(1_000_000, 1u8), (2_000_000, 2)] {
        a.clock = Some(now + 1);
        b.clock = Some(now);
        a.put("c", &[round; 100]).unwrap();
        b.put("c", &[round + 10; 100]).unwrap();
        a.sync().unwrap();
        b.sync().unwrap();
        a.sync().unwrap();
    }
    let names: Vec<String> = a.list().into_iter().map(|l| l.name).collect();
    let twins = names.iter().filter(|n| names.iter().filter(|m| m == n).count() > 1).count();
    assert_eq!(twins, 2, "no longer as found: every listed file should have its own name: {names:?}");
}
