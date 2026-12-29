// What the folder sent and had no answer to (src/sent.rs)
use commonty_storage::client::Client;
use commonty_storage::sent::{add, clear, SENT};
use tempfile::TempDir;

#[test]
fn threat_what_was_sent_is_read_back_in_order_and_no_name_is_readable_on_the_disk() {
    let dir = TempDir::new().unwrap();
    let at = dir.path().join("laptop");
    let (c, _) = Client::init(&at, "laptop").unwrap();
    assert!(c.sent().unwrap().is_empty());
    for i in 0..20 {
        add(&at, format!("rename secret-plan-{i}.txt").as_bytes()).unwrap();
    }
    let want: Vec<Vec<u8>> = (0..20).map(|i| format!("rename secret-plan-{i}.txt").into_bytes()).collect();
    assert_eq!(c.sent().unwrap(), want);
    let files: Vec<_> = std::fs::read_dir(at.join(SENT)).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(files.len(), 20);
    for f in &files {
        assert!(!std::fs::read(f).unwrap().windows(11).any(|w| w == b"secret-plan"));
    }
    // one cut short is empty in its place, the others are read
    let mut sorted = files.clone();
    sorted.sort();
    let b = std::fs::read(&sorted[3]).unwrap();
    std::fs::write(&sorted[3], &b[..b.len() / 2]).unwrap();
    let mut want = want;
    want[3].clear();
    assert_eq!(c.sent().unwrap(), want);
    clear(&at).unwrap();
    assert!(c.sent().unwrap().is_empty());
    clear(&at).unwrap();
}
