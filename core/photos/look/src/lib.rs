//! Finding things in a photo with models on this device (docs/design/
//! photos.md, Selecting): `Model` is what photos-select calls a `Finder`. One
//! model knows where a thing ends; the other what it is, for words and the
//! ready ones, and may be missing (words.rs).
use commonty_ai_engine::sam::{Answer, Sam, Say, Seen, MASK, SIDE};
use commonty_photos_core::recipe::Point;
use commonty_photos_select::{Ask, Finder, Found, Mask, Picture, Reading, Why};
use std::path::Path;
use std::sync::{Arc, OnceLock};

mod colour;
pub mod words;
pub use commonty_ai_engine::sam::{Size, SIZES};
use words::{Looked, Small, Words};

/// Opens the model of words; None while it is not here.
pub type Opens = Box<dyn Fn() -> Option<Words> + Send + Sync>;

pub struct Model(Arc<Both>);
pub(crate) struct Both { sam: Sam, open: Opens, words: OnceLock<Option<Words>> }

impl Model {
    /// `path`: the file of the model of that `size`, whose hash the caller has
    /// checked. `words` is asked once, when the first photo needs it.
    pub fn open(size: &Size, path: &Path, threads: usize, words: Opens) -> Result<Model, Why> {
        Ok(Model(Arc::new(Both { sam: Sam::open(size, path, threads).map_err(failed)?, open: words, words: OnceLock::new() })))
    }
}

fn failed(e: commonty_ai_engine::Error) -> Why { Why::Failed(e.to_string()) }

// what the second model reads is looked at when it is first asked
pub(crate) struct Read { model: Arc<Both>, seen: Seen, w: u32, h: u32, small: Small, looked: OnceLock<Result<Looked, Why>> }

impl Finder for Model {
    fn read(&self, p: &Picture) -> Result<Box<dyn Reading>, Why> {
        let seen = self.0.sam.look(&pressed(p, SIDE, SIDE)).map_err(failed)?;
        Ok(Box::new(Read { model: self.0.clone(), seen, w: p.w, h: p.h, small: words::small(p), looked: OnceLock::new() }))
    }
}

// The picture pressed into so many pixels, in sRGB: each of them the mean,
// falling off to the sides, of what it stands for.
pub(crate) fn pressed(p: &Picture, to_w: usize, to_h: usize) -> Vec<[f32; 3]> {
    let screen = |v: f32| { let v = v.clamp(0.0, 1.0); if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } };
    let parts = |n: u32, to: usize| -> Vec<(usize, Vec<f32>)> {
        let k = n as f32 / to as f32;
        let wide = k.max(1.0);
        (0..to).map(|i| {
            let mid = (i as f32 + 0.5) * k;
            let (a, b) = (((mid - wide).floor().max(0.0)) as usize, ((mid + wide).ceil() as usize).min(n as usize));
            let much: Vec<f32> = (a..b).map(|x| (1.0 - ((x as f32 + 0.5 - mid) / wide).abs()).max(0.0)).collect();
            let all: f32 = much.iter().sum();
            (a, much.into_iter().map(|m| m / all).collect())
        }).collect()
    };
    let w = p.w as usize;
    let (across, down) = (parts(p.w, to_w), parts(p.h, to_h));
    let mut rows = vec![[0f32; 3]; to_w * p.h as usize];
    for (row, out) in p.rgb.chunks_exact(w).zip(rows.chunks_exact_mut(to_w)) {
        let row: Vec<[f32; 3]> = row.iter().map(|c| c.map(screen)).collect();
        for (o, (from, much)) in out.iter_mut().zip(&across) {
            for (m, c) in much.iter().zip(&row[*from..]) { for k in 0..3 { o[k] += m * c[k]; } }
        }
    }
    let mut all = vec![[0f32; 3]; to_w * to_h];
    for (out, (from, much)) in all.chunks_exact_mut(to_w).zip(&down) {
        for (i, m) in much.iter().enumerate() {
            for (o, c) in out.iter_mut().zip(&rows[(from + i) * to_w..]) { for k in 0..3 { o[k] += m * c[k]; } }
        }
    }
    all
}

// how many of an answer's pixels are in it
fn size(a: &Answer) -> usize { a.mask.iter().filter(|&&v| v > 0.0).count() }
fn alike(a: &Answer, b: &Answer) -> f32 {
    let (mut both, mut either) = (0u32, 0u32);
    for (&a, &b) in a.mask.iter().zip(&b.mask) { both += u32::from(a > 0.0 && b > 0.0); either += u32::from(a > 0.0 || b > 0.0); }
    both as f32 / either.max(1) as f32
}

/// As good an answer as the best one, or nearly: it is believed.
const NEARLY: f32 = 0.1;
/// Two that share more than this are one thing.
const SAME: f32 = 0.85;
/// The least the model must think of an answer to a box's many places.
const SURE: f32 = 0.8;
/// How much larger than drawn a line round a thing is taken to be.
const ROOM: f32 = 1.15;
/// How many places it looks at along each side of a box.
const PLACES: usize = 6;

impl Read {
    pub(crate) fn looked(&self) -> Result<(&Words, &Looked), Why> {
        let words = self.model.words.get_or_init(|| (self.model.open)()).as_ref().ok_or(Why::NeedsModel)?;
        Ok((words, self.looked.get_or_init(|| Looked::new(words, &self.small)).as_ref().map_err(Clone::clone)?))
    }

    // as large as the photo that was read, its edge where the answer says 0
    fn found(&self, a: &Answer) -> Result<Found, Why> {
        let (w, h) = (self.w as usize, self.h as usize);
        let axis = |i: usize, n: usize| {
            let v = ((i as f32 + 0.5) * MASK as f32 / n as f32 - 0.5).clamp(0.0, (MASK - 1) as f32);
            (v as usize, (v as usize + 1).min(MASK - 1), v.fract())
        };
        let across: Vec<_> = (0..w).map(|x| axis(x, w)).collect();
        let mut cover = vec![0u8; w * h];
        for (y, out) in cover.chunks_exact_mut(w).enumerate() {
            let (y0, y1, fy) = axis(y, h);
            let (top, foot) = (&a.mask[y0 * MASK..], &a.mask[y1 * MASK..]);
            for (o, &(x0, x1, fx)) in out.iter_mut().zip(&across) {
                let v = (top[x0] * (1.0 - fx) + top[x1] * fx) * (1.0 - fy) + (foot[x0] * (1.0 - fx) + foot[x1] * fx) * fy;
                *o = ((v * 0.25 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Ok(Found { name: String::new(), sure: a.sure.clamp(0.0, 1.0), mask: Mask::new(self.w, self.h, cover)? })
    }

    fn ask(&self, at: &[(f32, f32, Say)]) -> Result<commonty_ai_engine::sam::Answers, Why> { self.seen.ask(at, None).map_err(failed) }

    fn point(&self, p: &Point) -> Result<Vec<Answer>, Why> {
        let mut all = self.ask(&[(p.x, p.y, Say::This)])?.three;
        all.retain(|a| size(a) > 0);
        let best = all.iter().map(|a| a.sure).fold(0.0, f32::max);
        // the whole first: the largest of those it believes; then the others, larger before smaller
        all.sort_by_key(|a| (a.sure < best - NEARLY, std::cmp::Reverse(size(a))));
        let mut out: Vec<Answer> = Vec::new();
        for a in all { if out.iter().all(|o| alike(o, &a) < SAME) { out.push(a); } }
        Ok(out)
    }

    fn circle(&self, line: &[Point]) -> Result<Vec<Answer>, Why> {
        let (mut a, mut b) = ((1f32, 1f32), (0f32, 0f32));
        for p in line { a = (a.0.min(p.x), a.1.min(p.y)); b = (b.0.max(p.x), b.1.max(p.y)); }
        // (a line drawn by hand cuts off an ear or a foot, so a little past it still counts)
        let (x, y) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let wider: Vec<Point> = line.iter().map(|p| Point { x: (x + (p.x - x) * ROOM).clamp(0.0, 1.0), y: (y + (p.y - y) * ROOM).clamp(0.0, 1.0) }).collect();
        let inside = Mask::outline(MASK as u32, MASK as u32, &wider)?;
        let mut one = self.ask(&[(a.0, a.1, Say::From), (b.0, b.1, Say::To)])?.one;
        // what is further out is not meant
        for (v, &c) in one.mask.iter_mut().zip(inside.cover()) { if c < 128 { *v = v.min(-2.0); } }
        Ok(if size(&one) > 0 { vec![one] } else { vec![] })
    }

    fn boxed(&self, r: &commonty_photos_core::recipe::Rect) -> Result<Vec<Answer>, Why> {
        let mut out: Vec<Answer> = Vec::new();
        let at = |v: f32| ((v * MASK as f32) as usize).min(MASK - 1);
        let slack = 1.5 / MASK as f32;
        let within = |i: usize| {
            let (x, y) = (((i % MASK) as f32 + 0.5) / MASK as f32, ((i / MASK) as f32 + 0.5) / MASK as f32);
            x >= r.x - slack && y >= r.y - slack && x <= r.x + r.w + slack && y <= r.y + r.h + slack
        };
        for i in 0..PLACES * PLACES {
            let p = Point { x: (r.x + r.w * ((i % PLACES) as f32 + 0.5) / PLACES as f32).min(1.0), y: (r.y + r.h * ((i / PLACES) as f32 + 0.5) / PLACES as f32).min(1.0) };
            if out.iter().any(|a| a.mask[at(p.y) * MASK + at(p.x)] > 0.0) { continue; }
            // the first that is wholly in the box: a thing, and not the wall behind it
            let whole = self.point(&p)?.into_iter().find(|a| a.sure >= SURE && a.mask.iter().enumerate().all(|(i, &v)| v <= 0.0 || within(i)));
            if let Some(a) = whole {
                // one that goes round an earlier one is the thing that was a part of
                out.retain(|o| o.mask.iter().zip(&a.mask).any(|(&o, &a)| o > 0.0 && a <= 0.0));
                out.push(a);
            }
        }
        Ok(out)
    }
}

impl Reading for Read {
    fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why> {
        ask.check()?;
        let all = match ask {
            Ask::Point(p) => self.point(p)?,
            Ask::Circle(line) => self.circle(line)?,
            Ask::Box(r) => self.boxed(r)?,
            Ask::Ready(r) => return self.ready(r),
            Ask::Words(w) => return self.words(w),
            Ask::Outline(_) | Ask::Brush { .. } => return Err(Why::Bad("selection")),
        };
        all.iter().map(|a| self.found(a)).collect()
    }

    fn ahead(&self) { let _ = self.looked(); }

    fn mend(&self, now: &Mask, places: &[(Point, bool)]) -> Result<Option<Mask>, Why> {
        if now.size() != (self.w, self.h) { return Err(Why::Bad("mask's size")); }
        let at: Vec<_> = places.iter().map(|(p, on)| (p.x, p.y, if *on { Say::This } else { Say::Not })).collect();
        // as the model says it: far above 0 in it, far below 0 outside
        let mid = |i: usize| (i as f32 + 0.5) / MASK as f32;
        let before: Vec<f32> = (0..MASK * MASK).map(|i| now.at(mid(i % MASK), mid(i / MASK)) * 20.0 - 10.0).collect();
        let a = self.seen.ask(&at, Some(&before)).map_err(failed)?.one;
        if size(&a) == 0 { return Ok(None); }
        Ok(Some(self.found(&a)?.mask))
    }
}
