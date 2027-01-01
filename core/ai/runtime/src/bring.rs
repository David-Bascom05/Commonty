//! Several files that one job needs, fetched by hash into a store until `go`
//! says no: the device locked, the network came to cost money, or the person
//! stopped it. What came stays, and asking again goes on from it.
use crate::fetch::Fetch;
use crate::list::ModelFile;
use crate::store::{Error, Store};
use std::io::{self, Read};

/// Why not all are here
#[derive(Debug)]
pub enum Not {
    /// `go` said no
    Now,
    Failed(Error),
}

/// Bytes that `files` still lack in `store`
pub fn lacking(store: &Store, files: &[ModelFile]) -> u64 {
    files.iter().filter(|f| store.path(f).is_none()).map(|f| f.size.saturating_sub(store.partial_len(f))).sum()
}

/// `go` is asked before each file and each read, `told` hears how many bytes are here of all
pub fn bring(store: &Store, files: &[ModelFile], source: &dyn Fetch, go: &(dyn Fn() -> bool + Sync), told: &mut dyn FnMut(u64)) -> Result<(), Not> {
    let mut before = 0;
    for f in files {
        if store.path(f).is_none() {
            let io = |e| Not::Failed(Error::Io(e));
            if !go() {
                return Err(Not::Now);
            }
            let have = store.partial_len(f);
            // whole already, and only its hash not yet looked at
            let inner: Box<dyn Read + Send> = if have == f.size { Box::new(io::empty()) } else { source.open(&f.url, have).map_err(io)? };
            store.receive(f, &mut Until { inner, go }, &mut |n| told(before + n)).map_err(|e| if go() { Not::Failed(e) } else { Not::Now })?;
        }
        before += f.size;
        told(before);
    }
    Ok(())
}

struct Until<'a> {
    inner: Box<dyn Read + Send>,
    go: &'a (dyn Fn() -> bool + Sync),
}

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !(self.go)() {
            // (`Interrupted` is tried again by some who read)
            return Err(io::Error::other("stopped"));
        }
        self.inner.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256_hex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    struct Served(Vec<(String, Vec<u8>)>, AtomicUsize);
    impl Fetch for Served {
        fn open(&self, url: &str, from: u64) -> io::Result<Box<dyn Read + Send>> {
            self.1.fetch_add(1, Ordering::SeqCst);
            let b = &self.0.iter().find(|(u, _)| u == url).ok_or(io::ErrorKind::NotFound)?.1;
            Ok(Box::new(io::Cursor::new(b[from as usize..].to_vec())))
        }
    }

    #[test]
    fn files_of_one_job_come_go_on_where_they_stopped_and_are_only_what_the_list_says() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path()).unwrap();
        let of = |name: &str, n: usize| (name.to_string(), vec![n as u8; n]);
        let all = vec![of("a", 1000), of("b", 3_000_000), of("c", 50)];
        let files: Vec<ModelFile> = all.iter().map(|(u, b)| ModelFile { quant: "t".into(), url: u.clone(), sha256: sha256_hex(b), size: b.len() as u64, projector: None }).collect();
        let source = Served(all, AtomicUsize::new(0));
        assert_eq!(lacking(&store, &files), 3_001_050);
        assert!(matches!(bring(&store, &files, &source, &|| false, &mut |_| ()), Err(Not::Now)));
        assert_eq!(source.1.load(Ordering::SeqCst), 0, "nothing is asked of the network");
        let got = AtomicU64::new(0);
        let some = || got.load(Ordering::SeqCst) < 1_500_000;
        assert!(matches!(bring(&store, &files, &source, &some, &mut |n| got.store(n, Ordering::SeqCst)), Err(Not::Now)));
        let left = lacking(&store, &files);
        assert!(left > 50 && left < 2_000_000, "what came stays: {left}");
        bring(&store, &files, &source, &|| true, &mut |n| got.store(n, Ordering::SeqCst)).unwrap();
        assert_eq!((got.load(Ordering::SeqCst), lacking(&store, &files)), (3_001_050, 0));
        let asked = source.1.load(Ordering::SeqCst);
        bring(&store, &files, &source, &|| true, &mut |_| ()).unwrap();
        assert_eq!(source.1.load(Ordering::SeqCst), asked, "what is here is not asked for");
        // another file under that address
        let other = ModelFile { sha256: "ab".repeat(32), ..files[0].clone() };
        assert!(matches!(bring(&store, std::slice::from_ref(&other), &source, &|| true, &mut |_| ()), Err(Not::Failed(Error::Mismatch { .. }))));
        assert!(store.path(&other).is_none());
    }
}
