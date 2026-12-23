//! Where a save writes in its bundle's file, and when a bundle goes.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

// a bundle's file that ends elsewhere than its record says takes nothing more
#[test]
fn a_save_goes_where_its_record_says() {
    let body = |seed: u32| (0..15_000u32).flat_map(|i| (i ^ seed).wrapping_mul(2_654_435_761).to_le_bytes()).collect::<Vec<u8>>();
    for by in [Some(100), Some(-100), None] {
        let tmp = TempDir::new().unwrap();
        let at = tmp.path().join("phone");
        let (mut c, _) = Client::init(&at, "phone").unwrap();
        c.put("one", &body(1)).unwrap();
        let file = std::fs::read_dir(at.join("cache")).unwrap().next().unwrap().unwrap().path();
        let mut bytes = std::fs::read(&file).unwrap();
        match by {
            Some(by) => {
                bytes.resize(bytes.len().strict_add_signed(by), 7);
                std::fs::write(&file, bytes).unwrap();
            }
            None => std::fs::rename(&file, tmp.path().join("aside")).unwrap(),
        }
        c.put("two", &body(2)).unwrap();
        assert!(c.get("two").unwrap() == body(2), "{by:?}");
        assert_eq!(c.get("one").is_ok(), by == Some(100));
        drop(c);
        assert!(Client::open(&at).unwrap().get("two").unwrap() == body(2), "opened again, {by:?}");
    }
}

// chunks cleanup moves are where they were until they are stored in another
// bundle, and only then the one they were in goes; whether this client's
// flushes send or only close bundles, and while a box takes nothing. A device
// that joins at any point reads them. Another device's pin stays
#[test]
fn a_bundle_goes_once_its_chunks_are_stored_elsewhere() {
    let body = |seed: u8, n: usize| {
        let mut v = vec![0; n];
        blake3::Hasher::new().update(&[seed]).finalize_xof().fill(&mut v);
        v
    };
    for closes_only in [false, true] {
        let tmp = TempDir::new().unwrap();
        let boxes = Arc::new(MemStore::new(1 << 30));
        let (mut c, key) = Client::init(&tmp.path().join("phone"), "phone").unwrap();
        c.attach(1, "r", "h", "b", boxes.clone());
        let joins = |name: &str| {
            let mut d = Client::recover(&tmp.path().join(name), name, &key).unwrap();
            d.attach(1, "r", "h", "b", boxes.clone());
            d.sync().unwrap();
            assert!(d.get("kept").unwrap() == body(1, 200_000), "{name}, closes only: {closes_only}");
            d
        };
        c.put("kept", &body(1, 200_000)).unwrap();
        c.put("large", &body(2, 1_600_000)).unwrap();
        c.sync().unwrap();
        let (old, chunk) = (*c.cat.bundles.keys().next().unwrap(), c.cat.manifests[&c.heads_of("kept")[0].content][0].id);
        let until = c.now() + 1000;
        c.cat.pins.insert(chunk, until);
        c.purge("large", "large").unwrap();
        c.upload_elsewhere = closes_only;
        let pieces = || boxes.list("pieces/").unwrap();
        let here = |c: &Client| {
            boxes.offline.store(true, Ordering::SeqCst);
            assert!(c.get("kept").unwrap() == body(1, 200_000), "without a box");
            boxes.offline.store(false, Ordering::SeqCst);
            for f in std::fs::read_dir(tmp.path().join("phone/cache")).unwrap() {
                let name = f.unwrap().file_name().into_string().unwrap();
                assert!(c.cat.bundles.keys().any(|b| commonty_storage::stripe::hex(b) == name), "{name} has no record");
            }
        };
        let before = pieces();
        boxes.fail_puts.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            let _ = c.gc();
            assert_eq!(c.cat.chunks[&chunk].bundle, old);
            assert!(c.cat.condemned.is_empty() && before.iter().all(|p| pieces().contains(p)));
            here(&c);
        }
        boxes.fail_puts.store(false, Ordering::SeqCst);
        let mut second = joins("second");
        c.gc().unwrap();
        assert_ne!(c.cat.chunks[&chunk].bundle, old, "moved");
        here(&c);
        let mut third = joins("third");
        for _ in 0..3 {
            c.sync().unwrap();
            c.gc().unwrap();
            second.sync().unwrap();
            third.sync().unwrap();
        }
        here(&c);
        assert_eq!(c.cat.pins.get(&chunk), Some(&until));
        assert!(!c.cat.bundles.contains_key(&old) && !before.iter().any(|p| pieces().contains(p)));
        joins("last");
    }
}
