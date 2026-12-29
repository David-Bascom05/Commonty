//! The budgets a person feels, on a large store: 100,000 records open and show
//! a first list in under 50 ms (release builds only).
mod once;

use commonty_records_store::app::{Db, Indexes, Table, Text};
use commonty_records_store::seal::Keys;
use commonty_records_store::Standing;
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::sync::Arc;
use std::time::Instant;
use once::Once;

const MAIL: Table = Table::new("mail", 1);
const SUBJECT: Text = Text::new("subject");
const FROM: Text = Text::new("from");

#[test]
#[cfg_attr(debug_assertions, ignore = "a budget: release builds only")]
fn a_large_store_shows_its_first_list_at_once() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[11; 32])), "personal");
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let open = || {
        let indexes = Indexes::default().by_value(&MAIL, FROM).words(&MAIL, SUBJECT);
        Db::open(&dir.path().join("a"), keys.clone(), Box::new(|_| Standing::Now), indexes).unwrap()
    };
    let mut db = open();
    db.sync(&boxes).unwrap();
    let t = Instant::now();
    for b in 0..100 {
        db.edit(&MAIL, |e| {
            for i in 0..1000 {
                let id = e.new_record();
                e.put(id, SUBJECT, format!("message number {i} of batch {b}"));
                e.put(id, FROM, format!("sender{}", i % 50));
            }
        })
        .unwrap();
    }
    eprintln!("write 100k {:?}", t.elapsed());
    let mut one = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        db.edit(&MAIL, |e| {
            let id = e.new_record();
            e.put(id, SUBJECT, "one");
        })
        .unwrap();
        one.push(t.elapsed());
    }
    one.sort();
    eprintln!("one write median {:?}", one[10]);
    let t = Instant::now();
    db.sync(&boxes).unwrap();
    eprintln!("sync {:?}", t.elapsed());
    drop(db);
    let t = Instant::now();
    let db = open();
    assert_eq!(db.list(&MAIL, 50).len(), 50);
    let first = t.elapsed();
    eprintln!("open and first list {first:?}");
    assert!(first.as_millis() < 50, "{first:?}");
    let t = Instant::now();
    drop(db.store().unwrap());
    eprintln!("store loaded {:?} later", t.elapsed());
}
