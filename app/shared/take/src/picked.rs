//! Files the person picked: opened when they are read, so one larger than
//! memory passes. On the desktop they have a path; the phone's picker gives
//! places to read from (android.rs)
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

type Open = Arc<dyn Fn() -> io::Result<File> + Send + Sync>;

#[derive(Clone)]
pub struct Picked {
    pub name: String,
    /// In bytes, where it is known before it is read
    pub size: Option<u64>,
    /// Seconds since 1970, 0 where it is not known
    pub modified: i64,
    open: Open,
}

impl Picked {
    pub fn new(name: String, size: Option<u64>, modified: i64, open: impl Fn() -> io::Result<File> + Send + Sync + 'static) -> Picked {
        Picked { name, size, modified, open: Arc::new(open) }
    }

    /// The file or folder at a path; what is wrong with it is said by `open`
    pub fn at(path: std::path::PathBuf) -> Picked {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let m = std::fs::metadata(&path).ok();
        let modified = m.as_ref().and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs() as i64);
        Picked::new(name, m.map(|m| m.len()), modified, move || match path.is_dir() {
            true => Err(io::Error::other("a folder, not a file")),
            false => File::open(&path),
        })
    }

    /// From its start, each time
    pub fn open(&self) -> io::Result<File> {
        (self.open)()
    }

    /// As `open`, and any part of it can be gone to: a file that only comes
    /// from its start on (one a phone's cloud app gives) is opened again to
    /// go back
    pub fn open_parts(&self) -> io::Result<Box<dyn ReadSeek>> {
        let mut f = self.open()?;
        if f.stream_position().is_ok() {
            return Ok(Box::new(io::BufReader::new(f)));
        }
        Ok(Box::new(io::BufReader::new(Forward { open: self.open.clone(), f, at: 0, len: None })))
    }
}

struct Forward {
    open: Open,
    f: File,
    at: u64,
    len: Option<u64>,
}

impl Read for Forward {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.f.read(buf)?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Forward {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => {
                // counted, not taken from what was said of it
                if self.len.is_none() {
                    self.at += io::copy(&mut self.f, &mut io::sink())?;
                    self.len = Some(self.at);
                }
                self.len.and_then(|l| l.checked_add_signed(n))
            }
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        if to < self.at {
            self.f = (self.open)()?;
            self.at = 0;
        }
        self.at += io::copy(&mut (&mut self.f).take(to - self.at), &mut io::sink())?;
        // past the end a read gives nothing, as in a file
        self.at = self.at.max(to);
        Ok(to)
    }
}

/// All of them read whole, as long as they are within `most` bytes together;
/// `too_large` is what is said when they are not
pub fn read_whole(files: &[Picked], most: u64, too_large: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    // by the sizes known: nothing is read
    if files.iter().filter_map(|f| f.size).fold(0, u64::saturating_add) > most {
        return Err(too_large.into());
    }
    let mut left = most;
    let mut out = Vec::new();
    for f in files {
        let mut bytes = Vec::new();
        f.open().and_then(|r| r.take(left.saturating_add(1)).read_to_end(&mut bytes)).map_err(|e| format!("{}: {e}", f.name))?;
        left = left.checked_sub(bytes.len() as u64).ok_or(too_large)?;
        out.push((f.name.clone(), bytes));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Picked {
        std::fs::write(dir.join(name), bytes).unwrap();
        Picked::at(dir.join(name))
    }

    #[test]
    fn files_are_read_whole_within_as_many_bytes_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut two = vec![file(dir.path(), "a", &[1; 600]), file(dir.path(), "b", &[2; 400])];
        assert_eq!(read_whole(&two, 1000, "too large").unwrap(), [("a".to_string(), vec![1; 600]), ("b".to_string(), vec![2; 400])]);
        assert_eq!(read_whole(&two, 999, "too large").unwrap_err(), "too large");
        // the same where no size is known, or a wrong one
        two[0].size = None;
        two[1].size = Some(1);
        assert_eq!(read_whole(&two, 1000, "too large").unwrap().len(), 2);
        assert_eq!(read_whole(&two, 999, "too large").unwrap_err(), "too large");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named_and_not_called_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let gone = file(dir.path(), "gone.pdf", b"x");
        std::fs::remove_file(dir.path().join("gone.pdf")).unwrap();
        let e = read_whole(&[gone], 1000, "too large").unwrap_err();
        assert!(e.starts_with("gone.pdf: ") && !e.contains("too large"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_only_comes_from_its_start_on_is_read_in_any_part() {
        let bytes: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
        let whole = bytes.clone();
        // a pipe: nothing in it can be gone back to
        let p = Picked::new("film".into(), None, 0, move || {
            let (r, mut w) = io::pipe()?;
            let all = whole.clone();
            std::thread::spawn(move || io::Write::write_all(&mut w, &all));
            Ok(File::from(std::os::fd::OwnedFd::from(r)))
        });
        let mut r = p.open_parts().unwrap();
        let mut part = |to: SeekFrom| {
            let at = r.seek(to).unwrap();
            let mut b = Vec::new();
            (&mut r).take(1000).read_to_end(&mut b).unwrap();
            (at, b)
        };
        assert_eq!(part(SeekFrom::Start(200_000)), (200_000, bytes[200_000..201_000].to_vec()));
        assert_eq!(part(SeekFrom::Start(5)), (5, bytes[5..1005].to_vec()));
        assert_eq!(part(SeekFrom::Current(10)), (1015, bytes[1015..2015].to_vec()));
        assert_eq!(part(SeekFrom::End(-10)), (299_990, bytes[299_990..].to_vec()));
        assert_eq!(part(SeekFrom::Start(300_100)), (300_100, vec![]));
        assert_eq!(part(SeekFrom::Start(0)), (0, bytes[..1000].to_vec()));
    }
}
