//! Blocks of pieces a device read a moment ago, as sealed and already checked:
//! small files saved together lie in one block, and each read asks for all of
//! it. Reads of one block at the same time ask once.
use commonty_storage_core::order::Hash;
use crate::Error;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

// 4 MB at most, of blocks of 64 KiB and the one a small file reaches into
const MOST: usize = 32;
pub(crate) const SMALL: u64 = 2 * crate::piece::BLOCK as u64;

// the piece (its fingerprint), and where in its file
type At = (Hash, u64);
type Kept = Arc<OnceLock<Option<Arc<Vec<u8>>>>>;

#[derive(Default)]
pub(crate) struct Blocks(Mutex<(HashMap<At, (u64, Kept)>, VecDeque<At>)>);

impl Blocks {
    /// `len` bytes at `offset` of the piece, kept or as `read` answers them
    /// (checked there). What could not be read is not kept, and one waiting
    /// for it then reads for itself, beside the others
    pub(crate) fn get(&self, piece: &Hash, offset: u64, len: u64, read: impl Fn() -> Result<Vec<u8>, Error>) -> Result<Arc<Vec<u8>>, Error> {
        if len > SMALL { return read().map(Arc::new); }
        let at = (*piece, offset);
        let kept = {
            let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
            match all.0.get(&at) {
                Some((n, kept)) if *n == len => kept.clone(),
                Some(_) => { drop(all); return read().map(Arc::new); }
                None => {
                    while all.1.len() >= MOST { if let Some(old) = all.1.pop_front() { all.0.remove(&old); } }
                    let kept = Kept::default();
                    all.0.insert(at, (len, kept.clone()));
                    all.1.push_back(at);
                    kept
                }
            }
        };
        let mut mine = None;
        let got = kept.get_or_init(|| match read() {
            Ok(b) => Some(Arc::new(b)),
            Err(e) => { mine = Some(e); None }
        });
        if let Some(b) = got { return Ok(b.clone()); }
        {
            let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if all.0.get(&at).is_some_and(|(_, k)| Arc::ptr_eq(k, &kept)) {
                all.0.remove(&at);
                all.1.retain(|a| *a != at);
            }
        }
        match mine { Some(e) => Err(e), None => read().map(Arc::new) }
    }
}
