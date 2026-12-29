//! A member who may read and not write (an organisation's guest): their device
//! reads everything, changes nothing on a box, and gets in nobody's way.
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, KeySigner, Ring};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use once::Once;

const T: Table = Table::new("notes", 1);
const A: Text = Text::new("a");

/// who may only read, and who is gone
type Roles = Arc<Mutex<(BTreeSet<[u8; 32]>, BTreeSet<[u8; 32]>)>>;

fn public(who: u8) -> [u8; 32] {
    KeySigner::public(&SigningKey::from_bytes(&[who; 32]))
}

fn open(dir: &Path, who: u8, roles: &Roles) -> Db {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "space");
    let roles = roles.clone();
    let accepts = move |signer: &[u8; 32]| {
        let roles = roles.lock().unwrap();
        match (roles.0.contains(signer), roles.1.contains(signer)) {
            (true, _) => Standing::Reads,
            (_, true) => Standing::Before,
            _ => Standing::Now,
        }
    };
    Db::open(dir, keys, Box::new(accepts), Indexes::default()).unwrap()
}

fn add(db: &mut Db, s: &str) -> bool {
    db.edit(&T, |e| {
        let id = e.new_record();
        e.put(id, A, s)
    })
    .is_ok()
}

fn all(db: &Db) -> BTreeSet<String> {
    db.list(&T, usize::MAX).into_iter().filter_map(|i| db.text(&T, i, A)).collect()
}

/// Every file of the box, as it is
fn held(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut under = vec![dir.to_path_buf()];
    while let Some(d) = under.pop() {
        for f in std::fs::read_dir(d).unwrap().map(Result::unwrap) {
            match f.file_type().unwrap().is_dir() {
                true => under.push(f.path()),
                false => drop(out.insert(f.path().display().to_string(), std::fs::read(f.path()).unwrap())),
            }
        }
    }
    out
}

/// Threat: a member given reading alone writes, or by opening the store stops
/// those who may
#[test]
fn a_reader_reads_all_and_changes_nothing() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let roles: Roles = Arc::default();
    roles.lock().unwrap().0.insert(public(12));
    let mut a = open(&dir.path().join("a"), 11, &roles);
    assert!(add(&mut a, "one"));
    a.sync(&boxes).unwrap();

    let mut guest = open(&dir.path().join("g"), 12, &roles);
    let before = held(&dir.path().join("box"));
    assert!(!add(&mut guest, "not mine to say"), "a reader wrote");
    guest.sync(&boxes).unwrap();
    guest.checkpoint(&boxes).unwrap();
    assert!(before == held(&dir.path().join("box")), "a reader changed the box");
    assert_eq!(all(&guest), all(&a));

    // writers go on: more join, agree and clean up without waiting for it
    let mut b = open(&dir.path().join("b"), 13, &roles);
    b.sync(&boxes).unwrap();
    assert!(add(&mut b, "two"));
    b.sync(&boxes).unwrap();
    a.sync(&boxes).unwrap();
    a.checkpoint(&boxes).unwrap();
    for _ in 0..3 {
        b.sync(&boxes).unwrap();
        a.sync(&boxes).unwrap();
    }
    assert!(a.store().unwrap().replica.settled().is_some());
    guest.sync(&boxes).unwrap();
    assert_eq!(all(&guest), all(&a));
    assert_eq!(all(&guest).len(), 2);
}

/// A member made a reader keeps what was counted; what had not left their
/// device is put to them, not dropped without a word
#[test]
fn a_member_made_a_reader_keeps_what_counted_and_is_told_of_the_rest() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let roles: Roles = Arc::default();
    let (mut a, mut b) = (open(&dir.path().join("a"), 11, &roles), open(&dir.path().join("b"), 12, &roles));
    a.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    assert!(add(&mut b, "counted"));
    b.sync(&boxes).unwrap();
    a.sync(&boxes).unwrap();
    assert!(add(&mut b, "not sent"));
    roles.lock().unwrap().0.insert(public(12));
    assert!(!add(&mut b, "after"), "a reader wrote");
    a.sync(&boxes).unwrap();
    let before = held(&dir.path().join("box"));
    b.sync(&boxes).unwrap();
    b.sync(&boxes).unwrap();
    assert!(before == held(&dir.path().join("box")), "a reader changed the box");
    assert!(all(&b).contains("counted") && !all(&a).contains("not sent"));
    let waiting: Vec<Vec<u8>> = b.unsent().into_iter().filter_map(|u| u.value).collect();
    assert!(waiting.contains(&b"not sent".to_vec()), "{waiting:?}");
    assert_eq!(b.unsent().len(), 1, "told once");
}
