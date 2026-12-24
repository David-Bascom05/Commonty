// A change kept while the client was away (inbox.rs `Change`): taken in on
// what it was made from, beside what came since, never over it.
use commonty_storage::client::Client;
use commonty_storage::inbox::{self, Change};
use commonty_storage::keys::Keys;
use tempfile::TempDir;

#[test]
fn a_kept_change_never_takes_the_place_of_what_came_since() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    let mut c = Client::create(&dir, "laptop", Keys::generate().unwrap()).unwrap();
    let first = c.put("notes", b"one").unwrap();
    let gone = c.put("gone", b"one").unwrap();
    c.save().unwrap();

    let change = |path: &str, data: Option<&[u8]>, base| Change { path: path.into(), data: data.map(<[u8]>::to_vec), base, over: vec![] };
    inbox::save_change(&dir, &change("notes", Some(b"mine"), Some(first)), 10).unwrap();
    inbox::save_change(&dir, &change("new", Some(b"made"), None), 11).unwrap();
    inbox::save_change(&dir, &change("gone", None, Some(gone)), 12).unwrap();
    for n in inbox::items(&dir).unwrap() {
        let sealed = std::fs::read(dir.join(inbox::INBOX).join(n)).unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"notes" || w == b"made1"), "sealed");
    }
    // both files written again before the changes are taken in
    c.put("notes", b"theirs").unwrap();
    c.put("gone", b"written again").unwrap();

    assert_eq!(c.take_inbox().unwrap(), 3);
    assert!(inbox::items(&dir).unwrap().is_empty());
    let mut notes: Vec<Vec<u8>> = c.heads_of("notes").iter().map(|v| c.read_version(v).unwrap()).collect();
    notes.sort();
    assert_eq!(notes, [b"mine".to_vec(), b"theirs".to_vec()], "both kept");
    assert_eq!(c.get("new").unwrap(), b"made");
    assert_eq!(c.get("gone").unwrap(), b"written again", "a delete takes only the version it saw");
}
