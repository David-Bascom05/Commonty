use std::collections::BTreeMap;
use std::io;

// a block device, a partition, an image file or an opened mapping, read at
// byte offsets
pub trait ReadAt {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()>;
    fn size(&self) -> u64;

    fn read_vec(&self, off: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut v = vec![0u8; len];
        self.read_at(off, &mut v)?;
        Ok(v)
    }
}

pub trait WriteAt {
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()>;
    fn size(&self) -> u64;

    // all that was written is on the device itself, and is read from there
    // next, not from the system's memory of it
    fn settle(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn past_end() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end of the device")
}

impl ReadAt for [u8] {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = off.checked_add(buf.len() as u64).ok_or_else(past_end)?;
        if end > self.len() as u64 {
            return Err(past_end());
        }
        buf.copy_from_slice(&self[off as usize..end as usize]);
        Ok(())
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl ReadAt for Vec<u8> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.as_slice().read_at(off, buf)
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl WriteAt for Vec<u8> {
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()> {
        let end = off.checked_add(data.len() as u64).ok_or_else(past_end)?;
        if end > self.len() as u64 {
            return Err(past_end());
        }
        self[off as usize..end as usize].copy_from_slice(data);
        Ok(())
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

impl<T: ReadAt + ?Sized> ReadAt for &mut T {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        (**self).read_at(off, buf)
    }
    fn size(&self) -> u64 {
        (**self).size()
    }
}

impl<T: WriteAt + ?Sized> WriteAt for &mut T {
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()> {
        (**self).write_at(off, data)
    }
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn settle(&mut self) -> io::Result<()> {
        (**self).settle()
    }
}

impl<T: ReadAt + ?Sized> ReadAt for &T {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        (**self).read_at(off, buf)
    }
    fn size(&self) -> u64 {
        (**self).size()
    }
}

impl<T: ReadAt + ?Sized> ReadAt for Box<T> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        (**self).read_at(off, buf)
    }
    fn size(&self) -> u64 {
        (**self).size()
    }
}

// an image file or a block device opened as a file; the size is taken once
pub struct FileDev {
    file: std::fs::File,
    size: u64,
}

impl FileDev {
    pub fn open(path: &std::path::Path) -> io::Result<Self> {
        let file = std::fs::File::open(path)?;
        Self::new(file)
    }
    /// To write over. A disk, or a part of one, only while nothing on it is in
    /// use: no filesystem mounted, no swap, no volume or container opened from
    /// it, on any of its partitions. For as long as this is open nothing can
    /// be. An image file is opened as it is
    pub fn open_rw(path: &std::path::Path) -> io::Result<Self> {
        let mut o = std::fs::OpenOptions::new();
        o.read(true).write(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
            if std::fs::metadata(path)?.file_type().is_block_device() {
                // the kernel's own word, asked and kept in one step
                let f = o.custom_flags(libc::O_EXCL).open(path).map_err(|e| match e.raw_os_error() {
                    Some(libc::EBUSY) => io::Error::new(io::ErrorKind::ResourceBusy, format!("{} is in use: something on it is mounted or open", path.display())),
                    _ => e,
                })?;
                // opened by name: still the disk, and not what took its place
                return if f.metadata()?.file_type().is_block_device() { Self::new(f) } else { Err(io::Error::other("no longer a disk")) };
            }
        }
        let f = o.open(path)?;
        // whether a disk is in use is not asked on other systems yet
        if !f.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, format!("{} is no file, and a disk is not written to on this system", path.display())));
        }
        Self::new(f)
    }
    /// The same opening once more, with its hold on the disk
    #[cfg(target_os = "linux")]
    pub(crate) fn same(&self) -> io::Result<std::fs::File> {
        self.file.try_clone()
    }
    pub fn new(mut file: std::fs::File) -> io::Result<Self> {
        use std::io::Seek;
        // a block device's metadata length is 0; seeking to the end works for both
        let size = file.seek(io::SeekFrom::End(0))?;
        Ok(FileDev { file, size })
    }
}

impl ReadAt for FileDev {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > self.size) {
            return Err(past_end());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::read_exact_at(&self.file, buf, off)
        }
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < buf.len() {
                let n = std::os::windows::fs::FileExt::seek_read(
                    &self.file,
                    &mut buf[done..],
                    off + done as u64,
                )?;
                if n == 0 {
                    return Err(past_end());
                }
                done += n;
            }
            Ok(())
        }
    }
    fn size(&self) -> u64 {
        self.size
    }
}

impl WriteAt for FileDev {
    fn settle(&mut self) -> io::Result<()> {
        self.file.sync_all()?;
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: an open file's descriptor; a hint, which may go unheard
            unsafe { libc::posix_fadvise(self.file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
        }
        Ok(())
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()> {
        if off.checked_add(data.len() as u64).is_none_or(|e| e > self.size) {
            return Err(past_end());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::FileExt::write_all_at(&self.file, data, off)
        }
        #[cfg(windows)]
        {
            let mut done = 0;
            while done < data.len() {
                done += std::os::windows::fs::FileExt::seek_write(
                    &self.file,
                    &data[done..],
                    off + done as u64,
                )?;
            }
            Ok(())
        }
    }
    fn size(&self) -> u64 {
        self.size
    }
}

// a window of a device: a partition of a disk, a logical volume's extent
pub struct Slice<D> {
    pub dev: D,
    pub start: u64,
    pub len: u64,
}

impl<D: ReadAt> ReadAt for Slice<D> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > self.len) {
            return Err(past_end());
        }
        self.dev.read_at(self.start + off, buf)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

// sorted, merged, non-empty byte ranges [start, end)
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct RangeSet {
    map: BTreeMap<u64, u64>,
}

impl RangeSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_ranges(r: impl IntoIterator<Item = (u64, u64)>) -> Self {
        let mut s = Self::new();
        for (a, b) in r {
            s.insert(a, b);
        }
        s
    }

    pub fn insert(&mut self, mut start: u64, mut end: u64) {
        if start >= end {
            return;
        }
        // the range before may touch or overlap
        if let Some((&s, &e)) = self.map.range(..=start).next_back() {
            if e >= start {
                start = s;
                end = end.max(e);
                self.map.remove(&s);
            }
        }
        let after: Vec<(u64, u64)> = self.map.range(start..=end).map(|(&s, &e)| (s, e)).collect();
        for (s, e) in after {
            end = end.max(e);
            self.map.remove(&s);
        }
        self.map.insert(start, end);
    }

    pub fn remove(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        let mut touched: Vec<(u64, u64)> = Vec::new();
        if let Some((&s, &e)) = self.map.range(..start).next_back() {
            if e > start {
                touched.push((s, e));
            }
        }
        touched.extend(self.map.range(start..end).map(|(&s, &e)| (s, e)));
        for (s, e) in touched {
            self.map.remove(&s);
            if s < start {
                self.map.insert(s, start);
            }
            if e > end {
                self.map.insert(end, e);
            }
        }
    }

    pub fn union(&mut self, other: &RangeSet) {
        for (a, b) in other.iter() {
            self.insert(a, b);
        }
    }

    pub fn subtract(&mut self, other: &RangeSet) {
        for (a, b) in other.iter() {
            self.remove(a, b);
        }
    }

    pub fn intersect(&self, start: u64, end: u64) -> RangeSet {
        let mut out = RangeSet::new();
        if start >= end {
            return out;
        }
        if let Some((_, &e)) = self.map.range(..start).next_back() {
            if e > start {
                out.map.insert(start, e.min(end));
            }
        }
        for (&s, &e) in self.map.range(start..end) {
            out.map.insert(s, e.min(end));
        }
        out
    }

    pub fn intersection(&self, other: &RangeSet) -> RangeSet {
        let mut out = RangeSet::new();
        for (a, b) in other.iter() {
            for (c, d) in self.intersect(a, b).iter() {
                out.map.insert(c, d);
            }
        }
        out
    }

    pub fn contains_range(&self, start: u64, end: u64) -> bool {
        if start >= end {
            return true;
        }
        match self.map.range(..=start).next_back() {
            Some((_, &e)) => e >= end,
            None => false,
        }
    }

    pub fn overlaps(&self, start: u64, end: u64) -> bool {
        !self.intersect(start, end).is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.map.iter().map(|(&a, &b)| (a, b))
    }

    pub fn total(&self) -> u64 {
        self.map.iter().map(|(a, b)| b - a).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn end(&self) -> u64 {
        self.map.iter().next_back().map(|(_, &e)| e).unwrap_or(0)
    }

    // every range widened outwards to whole blocks of `block` bytes
    pub fn aligned(&self, block: u64) -> RangeSet {
        RangeSet::from_ranges(
            self.iter()
                .map(|(a, b)| (a / block * block, b.div_ceil(block) * block)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn bits(s: &RangeSet, n: u64) -> Vec<bool> {
        (0..n).map(|i| s.contains_range(i, i + 1)).collect()
    }

    proptest! {
        #[test]
        fn rangeset_matches_a_bitmap(ops in proptest::collection::vec((any::<bool>(), 0u64..200, 0u64..40), 0..60)) {
            let mut s = RangeSet::new();
            let mut b = vec![false; 260];
            for (add, a, l) in ops {
                if add { s.insert(a, a + l) } else { s.remove(a, a + l) }
                for x in a..a + l { b[x as usize] = add; }
            }
            prop_assert_eq!(bits(&s, 260), b.clone());
            prop_assert_eq!(s.total(), b.iter().filter(|x| **x).count() as u64);
            // merged: no two ranges touch
            let r: Vec<_> = s.iter().collect();
            for w in r.windows(2) { prop_assert!(w[0].1 < w[1].0); }
            let i = s.intersect(50, 120);
            for x in 0..260u64 { prop_assert_eq!(i.contains_range(x, x + 1), (50..120).contains(&x) && b[x as usize]); }
        }
    }
}
