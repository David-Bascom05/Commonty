//! The promises dependents rely on: what one device writes another reads
//! through a shared place, the journal survives a reopen, and only a signed
//! object for its own name is read.
mod once;

use commonty_records::replica::set;
use commonty_records::Kind;
use commonty_records_store::seal::Keys;
use commonty_records_store::{envelope, Standing, Store};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::keys::{GenKeys, KeySigner, Ring};
use ed25519_dalek::SigningKey;
use std::path::Path;
use std::sync::Arc;
use once::Once;

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn open(dir: &Path, n: u8) -> Store {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    let keys = Keys::new(Arc::new(ring), Arc::new(key(n)), "personal");
    Store::open(dir, keys, Box::new(|s| if [11, 12].iter().any(|n| KeySigner::public(&key(*n)) == *s) { Standing::Now } else { Standing::Never })).unwrap()
}

#[test]
fn what_one_device_writes_another_reads() {
    let dir = tempfile::TempDir::new().unwrap();
    let place = Once(DirStore::create_local(&dir.path().join("box")).unwrap());
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (at_a, at_b) = (dir.path().join("a"), dir.path().join("b"));
    let mut a = open(&at_a, 11);
    a.sync(&boxes).unwrap();
    a.write(vec![set("notes", [1; 16], "text", Kind::Latest, b"", Some(b"hello"))], 1).unwrap();
    a.sync(&boxes).unwrap();
    let mut b = open(&at_b, 12);
    b.sync(&boxes).unwrap();
    let text = |s: &Store| s.replica.cells().record("notes", &[1; 16]).first().and_then(|(k, v)| commonty_records::state::shown(k.kind, v)).map(|v| v.bytes.to_vec());
    assert_eq!(text(&b).as_deref(), Some(&b"hello"[..]));
    let log = b.log();
    drop(b);
    let b = open(&at_b, 12);
    assert_eq!((b.log(), text(&b).as_deref()), (log, Some(&b"hello"[..])));
}

#[test]
fn only_an_object_signed_for_its_name_is_read() {
    let e = envelope::write("records/x/1", 0, &key(11), b"sealed");
    assert_eq!(envelope::read("records/x/1", &e).unwrap().sealed, b"sealed");
    assert!(envelope::read("records/x/2", &e).is_none());
    for i in 0..e.len() {
        let mut bad = e.clone();
        bad[i] ^= 1;
        assert!(envelope::read("records/x/1", &bad).is_none(), "byte {i}");
    }
    for n in 0..e.len() {
        assert!(envelope::read("records/x/1", &e[..n]).is_none());
    }
}
