//! Model files on a device or a box (docs/design/ai.md, Distribution and
//! checking; dictation.md, Models: download and storage). A file arrives
//! into a partial file, is hashed as it arrives, and is moved to its hash's
//! name only when hash and size match the list. Nothing reads a file that
//! is not at its hash's name, and only the store writes there: a file we
//! did not check never reaches a parser.
use crate::list::ModelFile;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// more bytes came than the list says the file has
    TooLong,
    /// the bytes that came are not the file the list names
    Mismatch { want: String, got: String },
    NotHex,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::TooLong => write!(f, "the file is longer than the model list says"),
            Error::Mismatch { want, got } => write!(f, "the file is not the one the model list names (want {want}, got {got})"),
            Error::NotHex => write!(f, "not a model file's hash"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub struct Store {
    dir: PathBuf,
}

/// One file held, by hash and size
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub sha256: String,
    pub size: u64,
}

impl Store {
    pub fn new(dir: &Path) -> io::Result<Store> {
        fs::create_dir_all(dir)?;
        Ok(Store { dir: dir.to_path_buf() })
    }

    fn named(&self, sha: &str) -> Result<PathBuf, Error> {
        if !crate::is_hex(sha, 64) {
            return Err(Error::NotHex);
        }
        Ok(self.dir.join(sha))
    }

    fn partial(&self, sha: &str) -> Result<PathBuf, Error> {
        Ok(self.dir.join(format!(".partial-{}", self.named(sha)?.file_name().and_then(|n| n.to_str()).unwrap_or(""))))
    }

    /// The checked file, if this store holds it at its full size
    pub fn path(&self, file: &ModelFile) -> Option<PathBuf> {
        let p = self.named(&file.sha256).ok()?;
        let meta = fs::symlink_metadata(&p).ok()?;
        (meta.is_file() && meta.len() == file.size).then_some(p)
    }

    /// Bytes of an interrupted download already here, to ask the source
    /// for the rest
    pub fn partial_len(&self, file: &ModelFile) -> u64 {
        self.partial(&file.sha256).ok().and_then(|p| fs::metadata(p).ok()).map_or(0, |m| m.len().min(file.size))
    }

    /// Takes the file's bytes from `src`, which starts at `partial_len`
    /// (the bytes before it are read back and hashed again). `progress`
    /// hears the bytes held so far. The file is at its name only if
    /// everything matched; otherwise the partial file is gone too
    pub fn receive(&self, file: &ModelFile, src: &mut dyn Read, progress: &mut dyn FnMut(u64)) -> Result<PathBuf, Error> {
        let done = self.named(&file.sha256)?;
        if let Some(p) = self.path(file) {
            return Ok(p);
        }
        let part = self.partial(&file.sha256)?;
        let mut hash = Sha256::new();
        let mut have = 0u64;
        if let Ok(mut old) = fs::File::open(&part) {
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = old.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
                have += n as u64;
            }
        }
        if have > file.size {
            let _ = fs::remove_file(&part);
            return Err(Error::TooLong);
        }
        let mut out = fs::OpenOptions::new().create(true).append(true).open(&part)?;
        let mut buf = vec![0u8; 1 << 20];
        let result = (|| -> Result<(), Error> {
            loop {
                let n = src.read(&mut buf)?;
                if n == 0 {
                    return Ok(());
                }
                have += n as u64;
                if have > file.size {
                    return Err(Error::TooLong);
                }
                hash.update(&buf[..n]);
                out.write_all(&buf[..n])?;
                progress(have);
            }
        })();
        if let Err(e) = result {
            if !matches!(e, Error::Io(_)) {
                let _ = fs::remove_file(&part);
            }
            return Err(e);
        }
        out.sync_all()?;
        drop(out);
        let got = hex::encode(hash.finalize());
        if have != file.size || got != file.sha256 {
            let _ = fs::remove_file(&part);
            return Err(Error::Mismatch { want: file.sha256.clone(), got });
        }
        fs::rename(&part, &done)?;
        Ok(done)
    }

    /// The whole file read back and hashed again: for a box's start, and
    /// a device that suspects its disk
    pub fn verify(&self, file: &ModelFile) -> Result<bool, Error> {
        let Some(p) = self.path(file) else { return Ok(false) };
        let mut f = fs::File::open(&p)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let ok = hex::encode(hash.finalize()) == file.sha256;
        if !ok {
            let _ = fs::remove_file(&p);
        }
        Ok(ok)
    }

    /// The path to hand to a backend: the file hashed again now, so a file
    /// changed or swapped in the folder after it arrived never reaches a
    /// parser (dictation.md, Threats). A file that fails is removed.
    pub fn checked(&self, file: &ModelFile) -> Result<PathBuf, Error> {
        let Some(p) = self.path(file) else {
            return Err(Error::Mismatch { want: file.sha256.clone(), got: "missing".into() });
        };
        if !self.verify(file)? {
            return Err(Error::Mismatch { want: file.sha256.clone(), got: "changed on disk".into() });
        }
        Ok(p)
    }

    /// Downloads a file from `source`, resuming what is here, retrying once
    /// from the start if the bytes were wrong
    pub fn fetch(&self, file: &ModelFile, source: &dyn crate::fetch::Fetch, progress: &mut dyn FnMut(u64)) -> Result<PathBuf, Error> {
        let mut first = source.open(&file.url, self.partial_len(file))?;
        match self.receive(file, &mut *first, progress) {
            Err(Error::Mismatch { .. } | Error::TooLong) => {
                let mut again = source.open(&file.url, 0)?;
                self.receive(file, &mut *again, progress)
            }
            other => other,
        }
    }

    /// Every checked file here
    /// (no folder yet is none; a folder that cannot be read is an error, never "no models")
    pub fn held(&self) -> Result<Vec<Held>, Error> {
        let rd = match fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for e in rd {
            let e = e?;
            let Ok(name) = e.file_name().into_string() else { continue };
            let meta = e.metadata()?;
            if crate::is_hex(&name, 64) && meta.is_file() {
                out.push(Held { sha256: name, size: meta.len() });
            }
        }
        out.sort_by(|a, b| a.sha256.cmp(&b.sha256));
        Ok(out)
    }

    pub fn remove(&self, sha256: &str) -> Result<(), Error> {
        let p = self.named(sha256)?;
        match fs::remove_file(p) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_for(bytes: &[u8]) -> ModelFile {
        ModelFile {
            quant: "Q4_K_M".into(),
            url: format!("https://huggingface.co/o/r/resolve/{}/m.gguf", "a".repeat(40)),
            sha256: crate::sha256_hex(bytes),
            size: bytes.len() as u64,
            projector: None,
        }
    }

    #[test]
    fn the_right_bytes_land_at_their_hash() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path()).unwrap();
        let bytes = vec![7u8; 3_000_000];
        let f = file_for(&bytes);
        let mut seen = 0;
        let p = s.receive(&f, &mut &bytes[..], &mut |n| seen = n).unwrap();
        assert_eq!(seen, 3_000_000);
        assert_eq!(s.path(&f), Some(p));
        assert!(s.verify(&f).unwrap());
        assert_eq!(s.held().unwrap(), vec![Held { sha256: f.sha256.clone(), size: 3_000_000 }]);
    }

    // a folder that cannot be read is said so: it is never "no models" (what holds the models may be
    // gone, or damaged, and a box that answers "none" would fetch them all again)
    #[test]
    fn a_folder_that_cannot_be_read_is_an_error_and_none_yet_is_none() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("models");
        let s = Store::new(&dir).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert!(s.held().unwrap().is_empty(), "no folder yet: none");
        std::fs::write(&dir, b"not a folder").unwrap();
        assert!(s.held().is_err(), "a file where the folder is: an error");
    }

    #[test]
    fn a_changed_byte_a_truncated_file_and_a_swapped_file_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path()).unwrap();
        let bytes = vec![1u8; 10_000];
        let f = file_for(&bytes);
        let mut changed = bytes.clone();
        changed[5000] ^= 1;
        assert!(matches!(s.receive(&f, &mut &changed[..], &mut |_| {}), Err(Error::Mismatch { .. })));
        assert!(matches!(s.receive(&f, &mut &bytes[..9_000], &mut |_| {}), Err(Error::Mismatch { .. })));
        assert!(matches!(s.receive(&f, &mut &[1u8; 10_001][..], &mut |_| {}), Err(Error::TooLong)));
        assert!(matches!(s.receive(&f, &mut &vec![2u8; 10_000][..], &mut |_| {}), Err(Error::Mismatch { .. })));
        assert_eq!(s.path(&f), None);
        assert!(s.held().unwrap().is_empty());
        assert_eq!(s.partial_len(&f), 0);
    }

    #[test]
    fn an_interrupted_download_resumes_and_still_checks_every_byte() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path()).unwrap();
        let bytes: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
        let f = file_for(&bytes);
        struct Breaks<'a>(&'a [u8], usize);
        impl Read for Breaks<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.1 >= 20_000 {
                    return Err(io::Error::other("cut"));
                }
                let n = buf.len().min(1000).min(self.0.len() - self.1);
                buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
                self.1 += n;
                Ok(n)
            }
        }
        assert!(matches!(s.receive(&f, &mut Breaks(&bytes, 0), &mut |_| {}), Err(Error::Io(_))));
        let at = s.partial_len(&f);
        assert_eq!(at, 20_000);
        s.receive(&f, &mut &bytes[at as usize..], &mut |_| {}).unwrap();
        assert!(s.verify(&f).unwrap());
    }

    #[test]
    fn checked_refuses_a_file_swapped_after_it_arrived() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path()).unwrap();
        let f = file_for(b"good weights");
        store.receive(&f, &mut &b"good weights"[..], &mut |_| {}).unwrap();
        assert!(store.checked(&f).is_ok());
        // another program rewrites it with the same length
        fs::write(dir.path().join(&f.sha256), b"evil weights").unwrap();
        assert!(store.checked(&f).is_err());
        assert!(store.path(&f).is_none(), "the bad file is gone");
    }

    #[test]
    fn fetch_retries_once_after_wrong_bytes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path()).unwrap();
        let f = file_for(b"the real model");
        let calls = AtomicUsize::new(0);
        let flaky = crate::fetch::FromFn(|_: &str| {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            Ok(if n == 0 { b"the reaL model".to_vec() } else { b"the real model".to_vec() })
        });
        store.fetch(&f, &flaky, &mut |_| {}).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let always_bad = crate::fetch::FromFn(|_: &str| Ok(b"the reaL model".to_vec()));
        let g = file_for(b"other model!!!");
        assert!(store.fetch(&g, &always_bad, &mut |_| {}).is_err());
        assert!(store.path(&g).is_none());
    }

    #[test]
    fn a_file_damaged_on_disk_is_dropped_by_verify() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path()).unwrap();
        let bytes = vec![3u8; 4096];
        let f = file_for(&bytes);
        let p = s.receive(&f, &mut &bytes[..], &mut |_| {}).unwrap();
        fs::write(&p, vec![4u8; 4096]).unwrap();
        assert!(!s.verify(&f).unwrap());
        assert_eq!(s.path(&f), None);
    }
}
