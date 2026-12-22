//! What the key store promises the app: a secret put under a name comes back
//! under that name and no other, the PIN-sealed file opens only with its PIN,
//! names are the app's own plain words, and a damaged file is refused.
use commonty_app_keystore::{check_name, Error, FileStore, KeyStore};

fn store(dir: &tempfile::TempDir) -> FileStore {
    // cheap Argon2 settings, so each test is fast
    FileStore::with_cost(dir.path().join("keys"), 64, 1)
}

#[test]
fn a_secret_put_under_a_name_comes_back_with_the_same_pin() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    s.put("device-key", b"thirty-two bytes of device key!!", Some("4821")).unwrap();
    let got = s.get("device-key", Some("4821")).unwrap().unwrap();
    assert_eq!(got.as_slice(), b"thirty-two bytes of device key!!");
}

#[test]
fn a_name_never_put_is_none_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(store(&dir).get("device-key", Some("4821")).unwrap(), None);
}

#[test]
fn a_wrong_pin_is_refused_and_a_missing_pin_asks_for_one() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    assert!(s.needs_pin());
    s.put("device-key", b"k", Some("4821")).unwrap();
    assert_eq!(s.get("device-key", Some("4822")).unwrap_err(), Error::Refused);
    assert_eq!(s.get("device-key", None).unwrap_err(), Error::NeedsPin);
    assert_eq!(s.put("other", b"k", None).unwrap_err(), Error::NeedsPin);
}

#[test]
fn put_replaces_what_was_kept_and_names_do_not_mix() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    s.put("a", b"one", Some("1111")).unwrap();
    s.put("b", b"two", Some("1111")).unwrap();
    s.put("a", b"three", Some("1111")).unwrap();
    assert_eq!(s.get("a", Some("1111")).unwrap().unwrap().as_slice(), b"three");
    assert_eq!(s.get("b", Some("1111")).unwrap().unwrap().as_slice(), b"two");
}

#[test]
fn names_are_short_lowercase_words_never_paths() {
    for good in ["device-key", "a", "key2", &"k".repeat(64)] {
        assert!(check_name(good).is_ok(), "{good}");
    }
    for bad in ["", "../device-key", "keys/x", "Device", "a b", "a.b", &"k".repeat(65)] {
        assert!(check_name(bad).is_err(), "{bad}");
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(store(&dir).put("../escape", b"x", Some("1111")).is_err());
}

#[test]
fn a_damaged_or_foreign_key_file_is_refused_without_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    s.put("device-key", b"kept", Some("1111")).unwrap();
    let path = dir.path().join("keys/device-key.sealed");
    let good = std::fs::read(&path).unwrap();
    let mut flipped = good.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    for bytes in [Vec::new(), b"not a key file".to_vec(), good[..20].to_vec(), flipped] {
        std::fs::write(&path, &bytes).unwrap();
        assert!(s.get("device-key", Some("1111")).is_err());
    }
}

#[test]
fn the_file_store_is_named_file_and_asks_nothing_more_for_presence() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir);
    assert_eq!(s.id(), "file");
    assert!(!s.kind().is_empty());
    assert!(s.presence("revoke a device").is_ok());
}
