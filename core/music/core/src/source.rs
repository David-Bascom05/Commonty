//! A file's bytes by range: what the store hands the player and the
//! importer for one original or small copy (music.md, Playing). The store
//! implements it over sealed storage, decrypting each chunk in memory;
//! nothing plaintext reaches the disk. It lives here, with no I/O, so the
//! store does not depend on the player's audio libraries.
use std::io;

/// Random access to one file's plaintext. Reads may come from any thread
/// (the player decodes on its own), in any order.
pub trait RangeSource: Send + Sync {
    /// The file's length in bytes.
    fn size(&self) -> u64;
    /// Fill `buf` from byte `at`. Returns how many bytes were read: all of
    /// `buf` unless the file ends first, 0 at or past the end. An error is
    /// for a read that failed (a box unreachable, a chunk that does not
    /// open), never for the end.
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize>;
    /// Whether each read is a wait on something elsewhere (a server, a box).
    /// A jump in such a file goes near its place at once, rather than read
    /// everything before it to land on it exactly.
    fn far(&self) -> bool {
        false
    }
    /// Its reader goes away: no other read is begun. Whether the one that
    /// waits for an answer may be left to end by itself: only where it holds
    /// no key and nothing of the person's.
    fn stop(&self) -> bool {
        false
    }
}

impl RangeSource for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Ok(at) = usize::try_from(at) else { return Ok(0) };
        if at >= self.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.len() - at);
        buf[..n].copy_from_slice(&self[at..at + n]);
        Ok(n)
    }
}

impl RangeSource for Vec<u8> {
    fn size(&self) -> u64 {
        self.as_slice().size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.as_slice().read_at(at, buf)
    }
}

impl<T: RangeSource + ?Sized> RangeSource for std::sync::Arc<T> {
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(at, buf)
    }
    fn far(&self) -> bool {
        (**self).far()
    }
    fn stop(&self) -> bool {
        (**self).stop()
    }
}

impl<T: RangeSource + ?Sized> RangeSource for Box<T> {
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(at, buf)
    }
    fn far(&self) -> bool {
        (**self).far()
    }
    fn stop(&self) -> bool {
        (**self).stop()
    }
}

/// A range source seen by the tag reader (`tags::read`), so one
/// implementation serves import and play.
pub struct Tagged<'a>(pub &'a dyn RangeSource);

impl crate::tags::Source for Tagged<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        if at > self.0.size() {
            return None;
        }
        let want = usize::try_from(self.0.size() - at).unwrap_or(usize::MAX).min(len);
        let mut buf = vec![0u8; want];
        let mut got = 0;
        while got < want {
            match self.0.read_at(at + got as u64, &mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(_) => return None,
            }
        }
        buf.truncate(got);
        Some(buf)
    }
}
