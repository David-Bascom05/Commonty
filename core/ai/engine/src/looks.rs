//! The networks that put a picture and words in one space (docs/design/photos.md, Search by what is in a photo), opened from
//! the files `core/looks/convert.py` writes. What the numbers mean, and how a line becomes word pieces, is `core/looks`.
use crate::net::native;
use crate::{Error, Raw};
use std::ffi::{CString, c_char, c_float, c_int};
use std::path::Path;

native! {
    fn ce_looks_open(path: *const c_char, use_gpu: c_int, threads: c_int) -> *mut Raw;
    fn ce_looks_close(l: *mut Raw);
    fn ce_looks_is(l: *mut Raw, wide: *mut c_int, longest: *mut c_int, patch: *mut c_int) -> c_int;
    fn ce_looks_pieces(l: *mut Raw, out: *mut u8, cap: usize) -> usize;
    fn ce_looks_words(l: *mut Raw, ids: *const i32, n: c_int, out: *mut c_float) -> c_int;
    fn ce_looks_picture(l: *mut Raw, patches: *const c_float, n: usize, out: *mut c_float) -> c_int;
}

pub struct Looks {
    raw: *mut Raw,
    /// of words, or of pictures
    pub words: bool,
    /// how many numbers a vector has
    pub wide: usize,
    /// how many pieces a line is, or patches a picture
    pub long: usize,
    /// a patch's side in pixels
    pub patch: usize,
}

// SAFETY: one thread at a time through `&mut self`.
unsafe impl Send for Looks {}

impl Looks {
    pub fn open(path: &Path, use_gpu: bool, threads: usize) -> Result<Looks, Error> {
        if !cfg!(commonty_nets) {
            return Err(Error::Engine);
        }
        crate::processor().map_err(|_| Error::Engine)?;
        let c = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        let (mut wide, mut long, mut patch) = (0, 0, 0);
        // SAFETY: `c` is a NUL-terminated string for the call; the numbers outlive theirs.
        let (raw, words) = unsafe {
            let raw = ce_looks_open(c.as_ptr(), use_gpu as c_int, threads.clamp(1, 64) as c_int);
            if raw.is_null() {
                return Err(Error::Model);
            }
            (raw, ce_looks_is(raw, &mut wide, &mut long, &mut patch) == 1)
        };
        Ok(Looks { raw, words, wide: wide as usize, long: long as usize, patch: patch as usize })
    }

    /// The word pieces of a words' network, as `core/looks` reads them
    pub fn pieces(&mut self) -> Result<Vec<u8>, Error> {
        // SAFETY: raw is live while self is; the second call is given the room the first asked for.
        unsafe {
            let mut out = vec![0; ce_looks_pieces(self.raw, std::ptr::null_mut(), 0)];
            let n = ce_looks_pieces(self.raw, out.as_mut_ptr(), out.len());
            if out.is_empty() || n != out.len() { Err(Error::Model) } else { Ok(out) }
        }
    }

    /// The vector of a line of `long` word pieces
    pub fn words(&mut self, ids: &[i32]) -> Result<Vec<f32>, Error> {
        let mut out = vec![0.0; self.wide];
        // SAFETY: both are valid for the lengths the layer holds them to.
        let rc = unsafe { ce_looks_words(self.raw, ids.as_ptr(), ids.len() as c_int, out.as_mut_ptr()) };
        if rc == 0 { Ok(out) } else { Err(Error::Engine) }
    }

    /// The vector of a picture in its patches: `long` of them, each `patch` by `patch`, its red, its green, its blue
    pub fn picture(&mut self, patches: &[f32]) -> Result<Vec<f32>, Error> {
        let mut out = vec![0.0; self.wide];
        // SAFETY: as `words`.
        let rc = unsafe { ce_looks_picture(self.raw, patches.as_ptr(), patches.len(), out.as_mut_ptr()) };
        if rc == 0 { Ok(out) } else { Err(Error::Engine) }
    }
}

impl Drop for Looks {
    fn drop(&mut self) {
        // SAFETY: raw came from ce_looks_open and is closed once.
        unsafe { ce_looks_close(self.raw) }
    }
}
