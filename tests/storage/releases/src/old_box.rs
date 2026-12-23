// a box of a set size over the release's own store
use super::storage::boxes::{DirStore, PieceStore};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Sized {
    pub inner: DirStore,
    pub away: AtomicBool,
}
impl Sized {
    fn up(&self) -> io::Result<&DirStore> {
        if self.away.load(Ordering::SeqCst) { Err(io::ErrorKind::NotConnected.into()) } else { Ok(&self.inner) }
    }
}
impl PieceStore for Sized {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.up()?.put(name, bytes) }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.up()?.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> { self.up()?.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.up()?.exists(name) }
    fn delete(&self, name: &str) -> io::Result<()> { self.up()?.delete(name) }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> { self.up()?.list(prefix) }
    fn free(&self) -> io::Result<u64> { self.up().map(|_| 1 << 40) }
    fn space(&self) -> io::Result<(u64, u64)> { self.free().map(|f| (f, 1 << 41)) }
    fn takes_checkpoints(&self) -> io::Result<bool> { self.up()?.takes_checkpoints() }
}
pub fn make(root: &std::path::Path, _service: bool) -> Sized {
    Sized { inner: DirStore::create(root).unwrap(), away: AtomicBool::new(false) }
}
