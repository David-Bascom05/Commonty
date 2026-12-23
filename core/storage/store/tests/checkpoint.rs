// Checkpoints at the boxes (docs/design/storage.md, Checkpoints): the
// recovery key typed once writes one when every box takes them; a box that
// fails to answer once does not stop that (it is asked again), and a box that
// says it is too old does, by name, so the person can update or remove it.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tempfile::TempDir;

// a box that fails `fails` times when asked what it can do, then says `takes`
struct Asked {
    inner: Arc<MemStore>,
    fails: AtomicUsize,
    takes: bool,
}

impl PieceStore for Asked {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> { self.inner.put(n, b) }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.inner.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.inner.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.inner.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.inner.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.inner.list(p) }
    fn free(&self) -> io::Result<u64> { self.inner.free() }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        if self.fails.load(Ordering::SeqCst) > 0 {
            self.fails.fetch_sub(1, Ordering::SeqCst);
            return Err(io::Error::other("timed out"));
        }
        Ok(self.takes)
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    commonty_storage::no_retention!();
}

fn setup(fails: usize, takes: bool) -> (TempDir, Client, Keys) {
    let tmp = TempDir::new().unwrap();
    let keys = Keys::generate().unwrap();
    let mut c = Client::create(&tmp.path().join("d"), "laptop", keys.clone()).unwrap();
    let b = Arc::new(Asked { inner: Arc::new(MemStore::new(1 << 30)), fails: AtomicUsize::new(fails), takes });
    c.attach(1, "r", "h", "box1", b);
    c.sync().unwrap();
    (tmp, c, keys)
}

#[test]
fn a_box_that_fails_to_answer_once_does_not_stop_checkpoints() {
    let (_tmp, mut c, keys) = setup(1, true);
    c.renew_with_root(&keys).unwrap();
    assert!(c.account().start > 0, "the chain is kept from the checkpoint");
    assert!(c.old_boxes().is_empty());
}

#[test]
fn a_box_too_old_for_checkpoints_is_named_and_nothing_breaks() {
    let (_tmp, mut c, keys) = setup(0, false);
    c.renew_with_root(&keys).unwrap();
    assert_eq!(c.account().start, 0, "no checkpoint while a box cannot read one");
    assert_eq!(c.old_boxes(), vec!["box1 (too old)".to_string()]);
}

#[test]
fn a_box_that_never_answers_holds_checkpoints_back_by_name() {
    let (_tmp, mut c, keys) = setup(usize::MAX, true);
    c.renew_with_root(&keys).unwrap();
    assert_eq!(c.account().start, 0, "only a box's own yes counts");
    assert_eq!(c.old_boxes(), vec!["box1 (not yet confirmed)".to_string()]);
}
