//! SAM 2.1, Meta's model that finds the thing at a place in a picture
//! (docs/design/photos.md, Selecting; the C layer is native/shim_sam.cpp). It
//! reads a picture once, and then answers about it quickly.
//!
//! The model is Meta's own file as Meta gives it out (Apache-2.0), in one of
//! the sizes of `SIZES`, named by its hash: whoever opens it has checked that
//! (the runtime's store). Its numbers are read from the places its table names
//! (sam/*.table), and nothing else of it.
use crate::{ce_sam_ask, ce_sam_close, ce_sam_forget, ce_sam_look, ce_sam_open, cpu_supported, Error, Raw};
use std::ffi::{c_int, CString};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// One size of the model. They answer alike; a larger one is surer, and slower.
#[derive(Debug, PartialEq, Eq)]
pub struct Size {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
    table: &'static str,
}

/// The smallest first.
pub static SIZES: [Size; 3] = [
    Size {
        name: "tiny",
        url: "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_tiny.pt",
        sha256: "7402e0d864fa82708a20fbd15bc84245c2f26dff0eb43a4b5b93452deb34be69",
        bytes: 156_008_466,
        table: include_str!("sam/tiny.table"),
    },
    Size {
        name: "base",
        url: "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_base_plus.pt",
        sha256: "a2345aede8715ab1d5d31b4a509fb160c5a4af1970f199d9054ccfb746c004c5",
        bytes: 323_606_802,
        table: include_str!("sam/base.table"),
    },
    Size {
        name: "large",
        url: "https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_large.pt",
        sha256: "2647878d5dfa5098f2f8649825738a9345572bae2d4350a2468587ece47dd318",
        bytes: 898_083_611,
        table: include_str!("sam/large.table"),
    },
];

/// The picture it takes is this wide and high, whatever shape the photo has.
pub const SIDE: usize = 1024;
/// An answer is this wide and high.
pub const MASK: usize = 256;
const MOST_PLACES: usize = 64;

/// What a place says about the thing looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Not = 0,
    This = 1,
    /// a box's top left corner, followed by its other
    From = 2,
    To = 3,
}

/// One answer: above 0 is in it, `MASK` by `MASK`, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub mask: Vec<f32>,
    /// how well the model thinks it covers the thing, 0 to 1
    pub sure: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answers {
    /// for several places or a box
    pub one: Answer,
    /// for one place, which may mean a thing, a part of it or more than it
    pub three: Vec<Answer>,
}

struct Model(Mutex<*mut Raw>);
// SAFETY: the pointer is used only while the lock is held
unsafe impl Send for Model {}
unsafe impl Sync for Model {}
impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: opened by ce_sam_open, closed once; no picture read by it is left, as each holds it
        unsafe { ce_sam_close(*self.0.get_mut().unwrap_or_else(|e| e.into_inner())) }
    }
}

#[derive(Clone)]
pub struct Sam { model: Arc<Model>, threads: c_int }

/// A picture it has read.
pub struct Seen { raw: *mut Raw, model: Arc<Model>, threads: c_int }
// SAFETY: the pointer is used only while the model's lock is held
unsafe impl Send for Seen {}
unsafe impl Sync for Seen {}
impl Drop for Seen {
    fn drop(&mut self) {
        let _one = self.model.0.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: made by ce_sam_look, let go once
        unsafe { ce_sam_forget(self.raw) }
    }
}

impl Sam {
    /// `path`: a file whose hash is that of `size`; the caller has checked it.
    pub fn open(size: &Size, path: &Path, threads: usize) -> Result<Sam, Error> {
        cpu_supported().map_err(|_| Error::Engine)?;
        let path = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        let table = CString::new(size.table).map_err(|_| Error::Model)?;
        // SAFETY: both are NUL-terminated for the call
        let raw = unsafe { ce_sam_open(path.as_ptr(), table.as_ptr()) };
        if raw.is_null() { return Err(Error::Model); }
        Ok(Sam { model: Arc::new(Model(Mutex::new(raw))), threads: threads.clamp(1, 64) as c_int })
    }

    /// Reads a picture of `SIDE` by `SIDE`, row by row, in sRGB from 0 to 1.
    pub fn look(&self, rgb: &[[f32; 3]]) -> Result<Seen, Error> {
        if rgb.len() != SIDE * SIDE || rgb.iter().flatten().any(|v| !v.is_finite()) { return Err(Error::Engine); }
        // the mean and the spread of the pictures it was taught with
        let (mean, spread) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let plain: Vec<f32> = (0..3).flat_map(|k| rgb.iter().map(move |p| (p[k] - mean[k]) / spread[k])).collect();
        let model = self.model.0.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the model is live and locked; `plain` holds 3 * SIDE * SIDE numbers
        let raw = unsafe { ce_sam_look(*model, plain.as_ptr(), self.threads) };
        drop(model);
        if raw.is_null() { Err(Error::Engine) } else { Ok(Seen { raw, model: self.model.clone(), threads: self.threads }) }
    }
}

impl Seen {
    /// What is at these places, x and y from 0 to 1. `before`: an earlier
    /// answer's mask, which the places correct.
    pub fn ask(&self, places: &[(f32, f32, Say)], before: Option<&[f32]>) -> Result<Answers, Error> {
        let bad = places.is_empty() || places.len() > MOST_PLACES || places.iter().any(|p| !(0.0..=1.0).contains(&p.0) || !(0.0..=1.0).contains(&p.1));
        if bad || before.is_some_and(|b| b.len() != MASK * MASK) { return Err(Error::Engine); }
        let xy: Vec<f32> = places.iter().flat_map(|p| [p.0, p.1]).collect();
        let say: Vec<c_int> = places.iter().map(|p| p.2 as c_int).collect();
        let before: Option<Vec<f32>> = before.map(|b| b.iter().map(|v| if v.is_finite() { v.clamp(-32.0, 32.0) } else { 0.0 }).collect());
        let (mut masks, mut sure, mut there) = (vec![0f32; 4 * MASK * MASK], [0f32; 4], 0f32);
        let model = self.model.0.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the model and the picture are live and locked, and each array has the length the C layer says
        let rc = unsafe {
            ce_sam_ask(*model, self.raw, xy.as_ptr(), say.as_ptr(), places.len() as c_int, before.as_ref().map_or(std::ptr::null(), |b| b.as_ptr()),
                self.threads, masks.as_mut_ptr(), sure.as_mut_ptr(), &mut there)
        };
        drop(model);
        if rc != 0 || masks.iter().chain(&sure).any(|v| !v.is_finite()) { return Err(Error::Engine); }
        let mut all: Vec<Answer> = masks.as_chunks::<{ MASK * MASK }>().0.iter().zip(sure).map(|(m, sure)| Answer { mask: m.to_vec(), sure }).collect();
        let three = all.split_off(1);
        let one = all.remove(0);
        // where the single answer wavers, the best of the three (as Meta's code does)
        let (mut firm, mut loose) = (0usize, 0usize);
        for &v in &one.mask { firm += usize::from(v > 0.05); loose += usize::from(v > -0.05); }
        let best = three.iter().max_by(|a, b| a.sure.total_cmp(&b.sure)).filter(|_| loose > 0 && (firm as f32) < 0.98 * loose as f32).cloned();
        Ok(Answers { one: best.unwrap_or(one), three })
    }
}
