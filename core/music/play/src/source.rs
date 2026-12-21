//! Reading a file by range (music.md, Playing): the store's `RangeSource`,
//! and the adapter Symphonia reads through. Nothing is written to disk.
pub use commonty_music_core::source::RangeSource;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

/// Fill `buf` from `at` as far as the file goes; how many bytes came.
pub fn read_full(src: &dyn RangeSource, at: u64, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match src.read_at(at + got as u64, &mut buf[got..])? {
            0 => break,
            n => got += n.min(buf.len() - got),
        }
    }
    Ok(got)
}

/// A range source as a reader with a cursor, for Symphonia.
pub(crate) struct Cursor {
    src: Arc<dyn RangeSource>,
    pos: u64,
}

impl Cursor {
    pub(crate) fn new(src: Arc<dyn RangeSource>) -> Self {
        Cursor { src, pos: 0 }
    }
}

impl Read for Cursor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.src.read_at(self.pos, buf)?.min(buf.len());
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Cursor {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let size = self.src.size();
        let p = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => size.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = p.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for Cursor {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.src.size())
    }
}
