//! Reading a file by range (music.md, Playing): the store's `RangeSource`,
//! and the adapter Symphonia reads through. Nothing is written to disk.
pub use commonty_music_core::source::RangeSource;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

/// How long the ID3v2 tag at a file's start is, by its first ten bytes: 0 without one.
pub fn tag_len(head: &[u8]) -> u64 {
    match head {
        [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] if (a | b | c | d) & 0x80 == 0 => {
            let size = [a, b, c, d].iter().fold(0, |n, x| n << 7 | u64::from(**x));
            size + if flags & 0x10 != 0 { 20 } else { 10 }
        }
        _ => 0,
    }
}

/// A file without its first bytes: the tag before the sound, often a whole
/// cover picture, which the player would else read to get past it.
pub(crate) struct Past(pub(crate) Arc<dyn RangeSource>, pub(crate) u64);

impl RangeSource for Past {
    fn size(&self) -> u64 {
        self.0.size().saturating_sub(self.1)
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_at(at.saturating_add(self.1), buf)
    }
    fn far(&self) -> bool {
        self.0.far()
    }
    fn stop(&self) -> bool {
        self.0.stop()
    }
}

/// Asked until it answers: a source says `NotConnected` when the network is
/// away, and that is no fault of the file. It is asked again, sooner at first
/// and then every two seconds, until it is back or the stream is let go.
pub(crate) fn when_back<T>(stop: &AtomicBool, ask: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let mut rest = 250;
    loop {
        match ask() {
            Err(e) if e.kind() == io::ErrorKind::NotConnected => {}
            r => return r,
        }
        for _ in 0..rest / 25 {
            if stop.load(Ordering::Acquire) {
                return Err(io::Error::other("let go of"));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        rest = (rest * 2).min(2000);
    }
}

/// A file that waits for the network: what plays goes on where it was.
pub(crate) struct Patient(pub(crate) Arc<dyn RangeSource>, pub(crate) Arc<AtomicBool>);

impl RangeSource for Patient {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        // a call of its own: `ask` borrows the buffer anew each time
        let buf = std::cell::RefCell::new(buf);
        when_back(&self.1, || self.0.read_at(at, &mut buf.borrow_mut()))
    }
    fn far(&self) -> bool {
        self.0.far()
    }
    fn stop(&self) -> bool {
        self.0.stop()
    }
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
