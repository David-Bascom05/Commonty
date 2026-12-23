//! Where a save writes in its bundle's file.
use commonty_storage::client::Client;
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
