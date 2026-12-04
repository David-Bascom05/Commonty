// Where boxes are: the region and home the Worker signed, the owner's own
// names for homes, and never what a box (or the box's config) says of itself.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::KeySigner;
use commonty_storage::locate::{box_place, home_message, where_message, Named, Seen, UNKNOWN};
use ed25519_dalek::SigningKey;
use std::sync::Arc;
use tempfile::TempDir;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn seen(by: &SigningKey, b: &SigningKey, region: &str, home: &str, at: u64) -> Seen {
    let box_key = b.public();
    Seen {
        box_key,
        region: region.into(),
        home: home.into(),
        at,
        sig: by.sign(where_message(&box_key, region, home, at).as_bytes()),
    }
}

fn named(by: &dyn KeySigner, b: &SigningKey, home: &str, at: u64) -> Named {
    let box_key = b.public();
    Named {
        box_key,
        home: home.into(),
        at,
        signer: by.public(),
        sig: by.sign(home_message(&box_key, home, at).as_bytes()),
    }
}

// four boxes, each claiming a region and home of its own when added
fn fleet(dir: &TempDir) -> (Client, Vec<SigningKey>) {
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let boxes: Vec<SigningKey> = (10..14).map(key).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(
            box_place(&b.public()),
            &format!("claimed-region-{i}"),
            &format!("claimed-home-{i}"),
            &format!("b{i}"),
            Arc::new(MemStore::new(1 << 30)),
        );
    }
    (c, boxes)
}

fn regions(c: &Client) -> Vec<u64> {
    let mut r: Vec<u64> = c.places().iter().map(|p| p.region).collect();
    r.sort();
    r.dedup();
    r
}

#[test]
fn without_a_worker_the_regions_given_count_offline() {
    let dir = TempDir::new().unwrap();
    let (c, _) = fleet(&dir);
    assert_eq!(regions(&c).len(), 4);
}

#[test]
fn a_box_s_own_region_is_ignored_once_the_worker_is_known() {
    let dir = TempDir::new().unwrap();
    let (mut c, boxes) = fleet(&dir);
    let worker = key(1);
    c.set_worker_key(worker.public()).unwrap();
    // nothing signed yet: one unknown region and home, whatever was claimed
    assert_eq!(regions(&c).len(), 1);
    assert!(c
        .located()
        .values()
        .all(|(r, h)| r == UNKNOWN && h == UNKNOWN));
    let homes: std::collections::BTreeSet<u64> = c.places().iter().map(|p| p.home).collect();
    assert_eq!(homes.len(), 1);

    // a box signs its own statement: not the Worker's key, not taken
    let liar = &boxes[0];
    c.take_where(vec![seen(liar, liar, "EU-FR", "mine", 5)], vec![])
        .unwrap();
    assert_eq!(c.located()[&box_place(&liar.public())].0, UNKNOWN);

    // the Worker's statements place them: two regions, three homes
    let s = vec![
        seen(&worker, &boxes[0], "NA-US-northeast", "aa", 10),
        seen(&worker, &boxes[1], "NA-US-northeast", "aa", 10),
        seen(&worker, &boxes[2], "NA-US-northeast", "bb", 10),
        seen(&worker, &boxes[3], "EU-DE", "cc", 10),
    ];
    c.take_where(s.clone(), vec![]).unwrap();
    assert_eq!(regions(&c).len(), 2);
    let p = c.places();
    assert_eq!(p[0].home, p[1].home);
    assert_ne!(p[0].home, p[2].home);
    assert_ne!(p[0].box_id, p[1].box_id);

    // a statement is for the box it names: moving it to another box breaks it
    let mut moved = seen(&worker, &boxes[3], "EU-DE", "cc", 20);
    moved.box_key = boxes[0].public();
    c.take_where(vec![moved], vec![]).unwrap();
    assert_eq!(
        c.located()[&box_place(&boxes[0].public())].0,
        "NA-US-northeast"
    );

    // an older statement does not undo a newer one; a newer one moves the box
    c.take_where(vec![seen(&worker, &boxes[0], "EU-FR", "zz", 3)], vec![])
        .unwrap();
    assert_eq!(
        c.located()[&box_place(&boxes[0].public())].0,
        "NA-US-northeast"
    );
    c.take_where(vec![seen(&worker, &boxes[0], "EU-FR", "zz", 30)], vec![])
        .unwrap();
    assert_eq!(c.located()[&box_place(&boxes[0].public())].0, "EU-FR");

    // kept beside the catalog, and checked again when read
    c.save().unwrap();
    let again = Client::open(&dir.path().join("laptop")).unwrap();
    assert_eq!(again.located(), c.located());
}

#[test]
fn the_owner_names_a_home_and_that_wins() {
    let dir = TempDir::new().unwrap();
    let (mut c, boxes) = fleet(&dir);
    let worker = key(1);
    c.set_worker_key(worker.public()).unwrap();
    c.take_where(
        vec![
            seen(&worker, &boxes[0], "EU-DE", "aa", 10),
            seen(&worker, &boxes[1], "EU-DE", "bb", 10),
        ],
        vec![],
    )
    .unwrap();
    let place = |i: usize| box_place(&boxes[i].public());
    assert_ne!(c.located()[&place(0)].1, c.located()[&place(1)].1);

    // a stranger's name, or a box's, is not taken
    let stranger = key(2);
    c.take_where(vec![], vec![named(&stranger, &boxes[1], "flat", 11)])
        .unwrap();
    c.take_where(vec![], vec![named(&boxes[1], &boxes[1], "flat", 12)])
        .unwrap();
    assert_eq!(c.located()[&place(1)].1, "worker:bb");

    // this device names both boxes' home: they are one home
    let me = c.device_key();
    c.take_where(
        vec![],
        vec![
            named(me.as_ref(), &boxes[0], "flat", 13),
            named(me.as_ref(), &boxes[1], "flat", 13),
        ],
    )
    .unwrap();
    assert_eq!(c.located()[&place(0)].1, "owner:flat");
    assert_eq!(c.located()[&place(0)].1, c.located()[&place(1)].1);
    // the Worker's id never matches an owner's name
    c.take_where(vec![seen(&worker, &boxes[2], "EU-DE", "flat", 14)], vec![])
        .unwrap();
    assert_ne!(c.located()[&place(2)].1, c.located()[&place(0)].1);
    // an empty name gives the box back to the home the Worker sees
    c.take_where(vec![], vec![named(me.as_ref(), &boxes[1], "", 15)])
        .unwrap();
    assert_eq!(c.located()[&place(1)].1, "worker:bb");
}

#[test]
fn a_box_with_no_address_heard_shares_the_unknown_home() {
    let dir = TempDir::new().unwrap();
    let (mut c, boxes) = fleet(&dir);
    let worker = key(1);
    c.set_worker_key(worker.public()).unwrap();
    // the Worker saw two boxes' regions but no address: one home with the
    // boxes nothing is signed for, not a house each
    c.take_where(
        vec![
            seen(&worker, &boxes[0], "EU-DE", UNKNOWN, 10),
            seen(&worker, &boxes[1], "EU-DE", UNKNOWN, 10),
        ],
        vec![],
    )
    .unwrap();
    let l = c.located();
    let place = |i: usize| box_place(&boxes[i].public());
    assert_eq!(l[&place(0)].1, UNKNOWN);
    assert_eq!(l[&place(0)].1, l[&place(1)].1);
    assert_eq!(l[&place(1)].1, l[&place(2)].1);
}
