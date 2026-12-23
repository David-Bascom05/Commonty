//! A box is gone for good. What only an older recovery commit still needs (a
//! file deleted and purged since) has to survive the next home too: all files
//! and retained history survive the loss of any one home (docs/design/storage.md).
//! Real authorities, five boxes in five homes.
#![cfg(unix)]
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::Keys;
use commonty_storage::repair::{run_box, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Throttle};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage::{recovery, Client};
use commonty_storage_core::place::Place;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Box5 {
    id: u64,
    disk: PathBuf,
    socket: PathBuf,
    store: Arc<dyn PieceStore>,
}

fn boxes(root: &Path, c: &mut Client) -> Vec<Box5> {
    (0..5u64)
        .map(|i| {
            let (disk, socket) = (root.join(format!("disk{i}")), root.join(format!("authority{i}.sock")));
            let authority = Arc::new(DirStore::create_local(&disk).unwrap());
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            std::thread::spawn(move || {
                commonty_storage::retention_rpc::serve_listener(listener,
                    vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))]).unwrap()
            });
            let store: Arc<dyn PieceStore> = Arc::new(DirStore::remote(&disk, &socket, 0));
            c.attach(100 + i, "region", &format!("home{i}"), &format!("box{i}"), store.clone());
            Box5 { id: 100 + i, disk, socket, store }
        })
        .collect()
}

// which pieces of the stripe these disks hold whole, live or retained
fn held(st: &Stripe, bs: &[&Box5]) -> Vec<u32> {
    (0..st.k + st.m)
        .filter(|i| {
            let name = piece_name(&st.bundle, st.k, st.m, *i);
            bs.iter().any(|b| {
                let s = DirStore::reading(&b.disk).unwrap();
                let mut all: Vec<Vec<u8>> = s.get(&name).into_iter().collect();
                all.extend(s.retained_versions_for_name(&name).unwrap_or_default().iter().filter_map(|v| s.read_retained(&name, &v.digest).ok()));
                all.iter().any(|b| recovery::verified_piece(st, *i as usize, b).is_ok())
            })
        })
        .collect()
}

fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

#[test]
fn what_only_an_older_commit_needs_when_a_box_is_gone_for_good() {
    let t = tempfile::tempdir().unwrap();
    let disks = tempfile::tempdir().unwrap();
    let (mut c, key) = Client::init(t.path(), "owner").unwrap();
    let bs = boxes(disks.path(), &mut c);
    let old = noise(7, 300_000);
    c.put("old", &old).unwrap();
    let r = c.flush().unwrap();
    assert!(c.protection_status().current_protected, "{r:?}");
    let st = c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    c.put("other", &noise(8, 300_000)).unwrap();
    c.flush().unwrap();
    c.delete("old").unwrap();
    c.purge("old", "old").unwrap();
    c.flush().unwrap();
    for _ in 0..4 {
        println!("gc: {:?}", c.gc().map(|r| (r.condemned, r.deleted)));
    }
    assert!(!c.cat.bundles.contains_key(&st.bundle), "the live catalog still uses it");
    let all: Vec<&Box5> = bs.iter().collect();
    let record = stripe_name(&st.bundle, st.k, st.m);
    println!("history only: pieces {:?} still held; stripe records left: {}", held(&st, &all), bs.iter().filter(|b| b.store.exists(&record).unwrap_or(false)).count());

    // the box with piece 0 is gone, disk and all
    let gone = bs.iter().find(|b| held(&st, &[b]).contains(&0)).unwrap();
    std::fs::rename(&gone.socket, gone.socket.with_extension("gone")).unwrap();
    std::fs::rename(&gone.disk, gone.disk.with_extension("gone")).unwrap();
    let left: Vec<&Box5> = bs.iter().filter(|b| b.id != gone.id).collect();
    println!("one box gone: {:?}", held(&st, &left));

    // the boxes' own repair, silence long past every wait
    let places: Vec<Place> = left.iter().map(|b| Place { id: b.id, region: 1, home: b.id, box_id: b.id, free: 1 << 30, up: true }).collect();
    let fleet = Fleet { places, stores: left.iter().map(|b| Some(b.store.clone())).collect() };
    let arbiter = LocalArbiter::from_seed([5; 32]);
    let signers = c.account().signers();
    for _ in 0..3 {
        for me in 0..left.len() {
            let throttle = Throttle::new(0);
            let h = Helpers { arbiter: &arbiter, throttle: &throttle, now: 2_000_000, full: FullCheck::ALWAYS, quiet: &Quiet::default() };
            let r = run_box(&fleet, me, &signers, &|_| u64::MAX, &h);
            println!("box {} round: {} stripe(s), rebuilt {}", left[me].id, r.stripes, r.rebuilt);
        }
    }
    let by_boxes = held(&st, &left);
    println!("after the boxes' repair: {by_boxes:?}");

    // a device saves something new: its commit looks at the older ones too
    c.put("new", &noise(9, 300_000)).unwrap();
    println!("save after the loss: {:?}", c.flush().map(|r| r.warnings));
    println!("protection: {:?}", c.protection_status());
    let by_device = held(&st, &left);
    println!("after a device's save: {by_device:?}");

    // a second home goes: recovery from the disks that are left alone
    let second = left.iter().find(|b| !held(&st, &[b]).is_empty()).unwrap();
    let last: Vec<PathBuf> = left.iter().filter(|b| b.id != second.id).map(|b| b.disk.clone()).collect();
    drop(c);
    let one = t.path().parent().unwrap().join(format!("out-{}-one", std::process::id()));
    let two = one.with_extension("two");
    let keys = Keys::from_recovery(&key).unwrap();
    let after_one = recovery::export(&left.iter().map(|b| b.disk.clone()).collect::<Vec<_>>(), &keys, &one);
    println!("recovered with one box gone: {after_one:?}");
    let after_two = recovery::export(&last, &keys, &two);
    println!("recovered with a second gone too: {after_two:?}");
    let found = std::fs::read_dir(&one).into_iter().flatten().flatten().any(|d| std::fs::read(d.path().join("old")).is_ok_and(|b| b == old));
    let _ = (std::fs::remove_dir_all(&one), std::fs::remove_dir_all(&two));

    assert!(found, "an older commit is not read by what its pieces are: {after_one:?}");
    assert_eq!(by_device, [0, 1, 2], "history is not made whole again, not even at the next save");
    assert!(after_two.is_ok(), "history is lost with the second home: {after_two:?}");
    assert_eq!(by_boxes, [0, 1, 2], "the boxes alone leave history short a piece until a device saves");
}
