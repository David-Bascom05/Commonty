//! OWLv2 (base), Google's model that finds what words name in a picture (docs/design/photos.md, Selecting; the C layer
//! is native/shim_owl.cpp). It reads a picture once; a line of words is then compared with what it saw, at once.
//!
//! The model is Google's own file as it is given out (Apache-2.0), named by its hash: whoever opens it has checked that
//! (the runtime's store). Its numbers are read from the places `owl.table` names, and nothing else of it.
use crate::{ce_owl_close, ce_owl_look, ce_owl_open, ce_owl_words, cpu_supported, Error, Raw};
use std::collections::HashMap;
use std::ffi::{c_int, CString};
use std::path::Path;
use std::sync::Mutex;

pub const URL: &str = "https://huggingface.co/google/owlv2-base-patch16-ensemble/resolve/cfd3195ba4ea9592eec887ded089f4c08eff231d/model.safetensors";
pub const SHA256: &str = "e1e130b9e404cf91a75ad45644c1da9d7fa5284085eecc864266a6923efb99e7";
pub const SIZE: u64 = 619_918_824;
/// Which letters go together in its words: a list that goes with the model (OpenAI's for CLIP, MIT).
pub const PIECES_URL: &str = "https://huggingface.co/google/owlv2-base-patch16-ensemble/resolve/cfd3195ba4ea9592eec887ded089f4c08eff231d/merges.txt";
pub const PIECES_SHA256: &str = "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a";
pub const PIECES_SIZE: u64 = 524_619;

/// A patch is this wide and high.
pub const PATCH: usize = 16;
/// A line of words is this many pieces.
pub const LONG: usize = 16;
/// What a place, and a line of words, is to the model.
pub const WIDE: usize = 512;
const EACH: usize = WIDE + 7;

pub struct Owl { raw: Mutex<*mut Raw>, threads: c_int }
// SAFETY: the pointer is used only while the lock is held
unsafe impl Send for Owl {}
unsafe impl Sync for Owl {}
impl Drop for Owl {
    fn drop(&mut self) {
        // SAFETY: opened by ce_owl_open, closed once
        unsafe { ce_owl_close(*self.raw.get_mut().unwrap_or_else(|e| e.into_inner())) }
    }
}

/// A thing seen at one place of the picture: its box, left, top, right and bottom from 0 to 1, and how sure it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing { pub at: [f32; 4], pub sure: f32 }

/// A picture it has read, in plain numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen { places: Vec<f32>, boxes: Vec<[f32; 4]> }

fn unit(v: f32) -> f32 { 1.0 / (1.0 + (-v).exp()) }
fn length(v: &[f32]) -> f32 { v.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-6 }

impl Owl {
    /// `path`: a file whose hash is `SHA256`; the caller has checked it.
    pub fn open(path: &Path, threads: usize) -> Result<Owl, Error> {
        cpu_supported().map_err(|_| Error::Engine)?;
        let path = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        let table = CString::new(include_str!("owl.table")).map_err(|_| Error::Model)?;
        // SAFETY: both are NUL-terminated for the call
        let raw = unsafe { ce_owl_open(path.as_ptr(), table.as_ptr()) };
        if raw.is_null() { return Err(Error::Model); }
        Ok(Owl { raw: Mutex::new(raw), threads: threads.clamp(1, 64) as c_int })
    }

    /// Reads a picture of `w` by `h`, row by row, in sRGB from 0 to 1. Its longer side is 128 to 1024: it was taught at
    /// 960, and a smaller one is read quicker.
    pub fn look(&self, rgb: &[[f32; 3]], w: usize, h: usize) -> Result<Seen, Error> {
        if !(128..=1024).contains(&w.max(h)) || w.min(h) == 0 || rgb.len() != w * h || rgb.iter().flatten().any(|v| !v.is_finite()) { return Err(Error::Engine); }
        let (across, down) = (w.div_ceil(PATCH), h.div_ceil(PATCH));
        let g = across.max(down);
        // the mean and the spread of the pictures it was taught with
        let (mean, spread) = ([0.481_454_66, 0.457_827_5, 0.408_210_73], [0.268_629_54, 0.261_302_6, 0.275_777_1]);
        let mut patches = Vec::with_capacity(across * down * PATCH * PATCH * 3);
        for p in 0..across * down {
            for k in 0..3 { for y in 0..PATCH { for x in 0..PATCH {
                // beyond the picture's edge: grey
                let (x, y) = ((p % across) * PATCH + x, (p / across) * PATCH + y);
                patches.push((if x < w && y < h { rgb[y * w + x][k] } else { 0.5 } - mean[k]) / spread[k]);
            } } }
        }
        let mut places = vec![0f32; across * down * EACH];
        let raw = self.raw.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the model is live and locked; both arrays have the length the C layer says
        let rc = unsafe { ce_owl_look(*raw, patches.as_ptr(), across as c_int, down as c_int, self.threads, places.as_mut_ptr()) };
        drop(raw);
        if rc != 0 || places.iter().any(|v| !v.is_finite()) { return Err(Error::Engine); }
        // A box is said from where its place is, a patch large: the patch of a picture 60 by 60, whatever this one is, for
        // that is what it learned with. (By the patch of a smaller picture, boxes come out a fifth too large at 640.)
        let from = |v: f32| (v + 1e-4).ln() - (-v + 1e-4).ln_1p();
        let one = 1.0 / 60.0;
        let boxes = places.as_chunks_mut::<EACH>().0.iter_mut().enumerate().map(|(i, p)| {
            let by = length(&p[..WIDE]);
            for v in &mut p[..WIDE] { *v /= by; }
            let on = |i: usize| from(((i as f32 + 0.5) / g as f32 + one / 2.0).min(1.0));
            let b = &p[WIDE + 3..];
            let (x, y, bw, bh) = (unit(b[0] + on(i % across)), unit(b[1] + on(i / across)), unit(b[2] + from(one)), unit(b[3] + from(one)));
            // from the square's to the picture's own
            let side = (g * PATCH) as f32;
            [(x - bw / 2.0) * side / w as f32, (y - bh / 2.0) * side / h as f32, (x + bw / 2.0) * side / w as f32, (y + bh / 2.0) * side / h as f32].map(|v| v.clamp(0.0, 1.0))
        }).collect();
        Ok(Seen { places, boxes })
    }

    /// What a line of `LONG` word pieces is to the model; `last` is the one that ends it.
    pub fn words(&self, ids: &[i32; LONG], last: usize) -> Result<Vec<f32>, Error> {
        let mut out = vec![0f32; WIDE];
        let raw = self.raw.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: as `look`; the C layer checks `last` and each piece
        let rc = unsafe { ce_owl_words(*raw, ids.as_ptr(), last as c_int, self.threads, out.as_mut_ptr()) };
        drop(raw);
        if rc != 0 || out.iter().any(|v| !v.is_finite()) { return Err(Error::Engine); }
        let by = length(&out);
        for v in &mut out { *v /= by; }
        Ok(out)
    }
}

impl Seen {
    /// At each place the thing there, and how sure it is that the words name it.
    pub fn named(&self, words: &[f32]) -> Result<Vec<Thing>, Error> {
        if words.len() != WIDE { return Err(Error::Engine); }
        Ok(self.places.as_chunks::<EACH>().0.iter().zip(&self.boxes).map(|(p, &at)| {
            let near: f32 = p[..WIDE].iter().zip(words).map(|(a, b)| a * b).sum();
            let (shift, scale) = (p[WIDE], p[WIDE + 1]);
            let scale = if scale > 0.0 { scale + 1.0 } else { scale.exp() };
            Thing { at, sure: unit((near + shift) * scale) }
        }).collect())
    }

    /// At each place the thing there, and how sure it is that it is one, whatever it may be.
    pub fn things(&self) -> Vec<Thing> {
        self.places.as_chunks::<EACH>().0.iter().zip(&self.boxes).map(|(p, &at)| Thing { at, sure: unit(p[WIDE + 2]) }).collect()
    }
}

/// How words are cut into the pieces the model knows.
pub struct Pieces { ids: HashMap<String, i32>, ranks: HashMap<(String, String), usize>, bytes: Vec<char> }

const BEGIN: i32 = 49_406;
const END: i32 = 49_407;
const MERGES: usize = 48_894;

impl Pieces {
    /// `list`: the file named by `PIECES_SHA256`.
    pub fn new(list: &str) -> Result<Pieces, Error> {
        // each byte as a letter that can be seen: itself where it is one, else the next beyond 255
        let seen = |b: u32| (33..=126).contains(&b) || (161..=172).contains(&b) || (174..=255).contains(&b);
        let (mut bytes, mut next) = (vec![], 256);
        for b in 0..256 { bytes.push(char::from_u32(if seen(b) { b } else { next += 1; next - 1 }).ok_or(Error::Model)?); }
        let mut names: Vec<String> = (0..256).filter(|&b| seen(b)).chain((0..256).filter(|&b| !seen(b))).map(|b| bytes[b as usize].to_string()).collect();
        names.extend_from_within(..);
        for n in &mut names[256..] { n.push_str("</w>"); }
        let mut ranks = HashMap::new();
        for line in list.lines().skip(1).filter(|l| !l.is_empty()) {
            let (a, b) = line.split_once(' ').ok_or(Error::Model)?;
            ranks.insert((a.to_string(), b.to_string()), ranks.len());
            names.push(format!("{a}{b}"));
        }
        if ranks.len() != MERGES { return Err(Error::Model); }
        Ok(Pieces { ids: names.into_iter().zip(0..).collect(), ranks, bytes })
    }

    /// A line for `Owl::words`; None where it is too long for the model.
    pub fn line(&self, words: &str) -> Option<([i32; LONG], usize)> {
        let mut ids = [0; LONG];
        ids[0] = BEGIN;
        let mut n = 1;
        for w in cut(&words.to_lowercase()) {
            let mut parts: Vec<String> = w.bytes().map(|b| self.bytes[usize::from(b)].to_string()).collect();
            if let Some(l) = parts.last_mut() { l.push_str("</w>"); }
            // the pair that comes first in the list is joined first
            while let Some((_, i)) = parts.windows(2).enumerate().filter_map(|(i, p)| Some((*self.ranks.get(&(p[0].clone(), p[1].clone()))?, i))).min() {
                let b = parts.remove(i + 1);
                parts[i].push_str(&b);
            }
            for p in parts {
                if n + 1 >= LONG { return None; }
                ids[n] = *self.ids.get(&p)?;
                n += 1;
            }
        }
        ids[n] = END;
        Some((ids, n))
    }
}

// letters together, each digit by itself, signs together, and the ends of "it's" and "they're"
fn cut(s: &str) -> Vec<&str> {
    let kind = |c: char| if c.is_alphabetic() { 0 } else if c.is_numeric() { 1 } else { 2 };
    let (mut out, mut rest) = (vec![], s.trim_start());
    while let Some(c) = rest.chars().next() {
        let end = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"].iter().find(|e| rest.starts_with(**e)).map(|e| e.len());
        let end = end.unwrap_or_else(|| if kind(c) == 1 { c.len_utf8() } else { rest.find(|d: char| d.is_whitespace() || kind(d) != kind(c)).unwrap_or(rest.len()) });
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    out
}
