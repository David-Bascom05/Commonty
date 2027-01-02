//! Which photos are shots of one moment, and which are the same picture kept
//! twice (photos.md, Similar photos and comparing), by sums that need no
//! model. Nothing here changes a photo: it says which belong together, which
//! of them is best, and how sure that is.
//!
//! A device works out a `Look` of each photo from its tile, once. Series and
//! copies are then found from the looks and what the library knows.
use crate::copies::original_of;
use crate::alike::{sharpness, Grey};
use crate::library::{Item, Library};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type Id = [u8; 32];

// a look's grey is this many squares a side, its tint this many
const SIDE: usize = 24;
const TINTS: usize = 4;
/// A look as bytes: its grey, its tint, its sharpness.
pub const LOOK: usize = SIDE * SIDE + 2 * TINTS * TINTS + 4;

/// What is kept of a photo to tell it from others: 576 greys, 16 tints and
/// how sharp its tile is. No picture can be made of it again but a blur.
#[derive(Clone, Debug, PartialEq)]
pub struct Look { grey: [u8; SIDE * SIDE], tint: [u8; 2 * TINTS * TINTS], pub sharp: f32 }

impl Look {
    /// Of a square tile, `side` pixels a side, in red, green and blue.
    pub fn of(side: usize, rgb: &[u8]) -> Option<Look> {
        if side < SIDE || rgb.len() != side.checked_mul(side)?.checked_mul(3)? { return None; }
        let mean = |n: usize, x: usize, y: usize, of: fn(&[u8]) -> f32| {
            let (x0, x1, y0, y1) = (x * side / n, (x + 1) * side / n, y * side / n, (y + 1) * side / n);
            let sum: f32 = (y0..y1).map(|y| rgb[3 * (y * side + x0)..3 * (y * side + x1)].chunks_exact(3).map(of).sum::<f32>()).sum();
            sum / ((x1 - x0) * (y1 - y0)) as f32
        };
        let light = |p: &[u8]| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
        let (mut grey, mut tint) = ([0; SIDE * SIDE], [0; 2 * TINTS * TINTS]);
        for (i, g) in grey.iter_mut().enumerate() { *g = mean(SIDE, i % SIDE, i / SIDE, light).round() as u8; }
        for i in 0..TINTS * TINTS {
            let at = |of| mean(TINTS, i % TINTS, i / TINTS, of);
            tint[2 * i] = (128.0 + at(|p| (f32::from(p[0]) - f32::from(p[1])) / 2.0)).round() as u8;
            tint[2 * i + 1] = (128.0 + at(|p| (f32::from(p[2]) - f32::from(p[1])) / 2.0)).round() as u8;
        }
        let px = rgb.chunks_exact(3).map(|p| light(p).round() as u8).collect();
        Some(Look { grey, tint, sharp: sharpness(&Grey::new(side, side, px)?) })
    }

    pub fn bytes(&self) -> [u8; LOOK] {
        let mut out = [0; LOOK];
        out[..SIDE * SIDE].copy_from_slice(&self.grey);
        out[SIDE * SIDE..LOOK - 4].copy_from_slice(&self.tint);
        out[LOOK - 4..].copy_from_slice(&self.sharp.to_le_bytes());
        out
    }
    pub fn read(b: &[u8; LOOK]) -> Option<Look> {
        let sharp = f32::from_le_bytes(b[LOOK - 4..].try_into().ok()?);
        Some(Look { grey: b[..SIDE * SIDE].try_into().ok()?, tint: b[SIDE * SIDE..LOOK - 4].try_into().ok()?, sharp: if sharp.is_finite() { sharp } else { 0.0 } })
    }

    // the mean difference of their tints, in parts of 255
    fn tinted(&self, o: &Look) -> f32 { apart(&self.tint, &o.tint) / 255.0 }
}

fn apart(a: &[u8], b: &[u8]) -> f32 { a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>() as f32 / a.len() as f32 }

// a hand moves the picture by this many squares at most between two shots
const HAND: i32 = 3;

impl Look {
    // its greys without the mean of each row: sky over land is every view's,
    // what stands before it is this one's
    fn stood(&self) -> [f32; SIDE * SIDE] {
        let mut out = [0.0; SIDE * SIDE];
        for (row, of) in out.chunks_exact_mut(SIDE).zip(self.grey.chunks_exact(SIDE)) {
            let mean = of.iter().map(|g| u32::from(*g)).sum::<u32>() as f32 / SIDE as f32;
            for (o, g) in row.iter_mut().zip(of) { *o = f32::from(*g) - mean; }
        }
        out
    }
}

/// How alike two photos look: 1 the same, 0 nothing in common. One may be
/// moved from the other by as much as a hand moves between two shots.
pub fn close(a: &Look, b: &Look) -> f32 {
    let tint = 2.0 * (a.tinted(b) - 0.02).max(0.0);
    if 1.0 - tint < MAYBE { return 0.0; }
    let (p, q) = (a.stood(), b.stood());
    let much = |of: &[f32]| of.iter().map(|v| v * v).sum::<f32>() / of.len() as f32;
    // as good as the same all along each row: nothing stands in it to go by
    let (pp, qq) = (much(&p), much(&q));
    if pp < 4.0 && qq < 4.0 { return if apart(&a.grey, &b.grey) < 6.0 { (1.0 - tint).max(0.0) } else { 0.0 }; }
    if pp < 1.0 || qq < 1.0 { return 0.0; }
    let mut best = 0.0f32;
    for dy in -HAND..=HAND {
        for dx in -HAND..=HAND {
            let side = SIDE as i32;
            let (w, mut n, mut sa, mut sb, mut aa, mut bb, mut ab) = ((side - dx.abs()) as usize, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in (-dy).max(0)..side - dy.max(0) {
                let (i, j) = ((y * side + (-dx).max(0)) as usize, ((y + dy) * side + dx.max(0)) as usize);
                for (x, z) in p[i..i + w].iter().zip(&q[j..j + w]) { sa += x; sb += z; aa += x * x; bb += z * z; ab += x * z; }
                n += w as f32;
            }
            let (va, vb) = (aa - sa * sa / n, bb - sb * sb / n);
            if va >= n && vb >= n { best = best.max((ab - sa * sb / n) / (va * vb).sqrt()); }
        }
    }
    (best - tint).clamp(0.0, 1.0)
}

// shots of one moment are at most this far apart, one from the next
const NEXT: i64 = 10;
// and the whole of a series at most this long: what goes on is a scene
const LONGEST: i64 = 120;
// so alike, and it may be of the series; so alike, and it is. Of 30 made-up
// landscapes and 17 openly licensed photos, two views are under 0.78, and of
// second shots of one view nineteen in twenty over 0.82
const MAYBE: f32 = 0.70;
const SURE: f32 = 0.80;

/// What is seen of the faces of a photo, in parts of 1, by whoever can: how
/// many have open eyes, how many are turned here, and whether one is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Faces { pub open: f32, pub turned: f32, pub cut: bool }

/// What is known of a photo's looks on this device. `faces` is None while
/// nothing here finds them.
pub trait Seen {
    fn look(&self, id: &Id) -> Option<&Look>;
    /// How alike two are (`close`), 0 where one was not looked at. It is most
    /// of the work of finding series: whoever keeps the looks may keep this.
    fn like(&self, a: &Id, b: &Id) -> f32 { match (self.look(a), self.look(b)) { (Some(a), Some(b)) => close(a, b), _ => 0.0 } }
    fn faces(&self, _id: &Id) -> Option<Faces> { None }
}
impl Seen for HashMap<Id, Look> { fn look(&self, id: &Id) -> Option<&Look> { self.get(id) } }

/// Shots of one moment, in the order they were taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Series { pub ids: Vec<Id>, pub best: Id, pub sure: bool }

// a photo by itself: never Hidden's, Trash's, a part of another or a video
pub(crate) fn plain(lib: &Library) -> impl Iterator<Item = &Item> { lib.items.values().filter(|i| !i.hidden && i.trashed.is_none() && i.media != 1 && lib.lead(i).is_none()) }

// the original an edited copy is shown with: no shot of its own. None for one
// that stands by itself, and where the original is not there
pub(crate) fn copy(lib: &Library, i: &Item) -> Option<Id> {
    let s = i.stands();
    if s.apart || s.beside.is_some() { return None; }
    original_of(i).filter(|o| *o != i.id && lib.get(o).is_some_and(|o| !o.hidden && o.trashed.is_none() && lib.lead(o).is_none() && o.archived() == i.archived()))
}
// the one the person put it beside; beside a copy is beside its original
pub(crate) fn beside(lib: &Library, i: &Item) -> Option<Id> {
    let to = i.stands().beside?;
    Some(lib.get(&to).and_then(|t| copy(lib, t)).unwrap_or(to)).filter(|t| *t != i.id)
}

/// The series there are. What the person took out of one is in none, what
/// they put in one is in that one (`Stands`), and edited copies are left out:
/// they are with their originals (closed.rs).
pub fn series(lib: &Library, seen: &impl Seen) -> Vec<Series> {
    let mut all: Vec<&Item> = plain(lib).filter(|i| copy(lib, i).is_none()).collect();
    all.sort_by_key(|i| (i.taken, i.id));
    struct Open<'a> { of: Vec<&'a Item>, sure: bool }
    let (mut open, mut done): (Vec<Open>, Vec<Open>) = (Vec::new(), Vec::new());
    for i in all.iter().copied().filter(|i| beside(lib, i).is_none()) {
        // by itself, unless something is put beside it
        if i.screenshot || i.stands().apart { done.push(Open { of: vec![i], sure: true }); continue; }
        let (still, over): (Vec<Open>, Vec<Open>) = open.into_iter().partition(|o| i.taken - o.of[o.of.len() - 1].taken <= NEXT && i.taken - o.of[0].taken <= LONGEST);
        open = still;
        done.extend(over);
        // to the one it is most like, by its last shots: a scene changes as it goes
        let like = |o: &Open| {
            if o.of[0].camera != i.camera || o.of[0].archived() != i.archived() { return 0.0; }
            o.of.iter().rev().take(3).map(|x| seen.like(&i.id, &x.id)).fold(0.0, f32::max)
        };
        let best = open.iter_mut().map(|o| (like(o), o)).max_by(|a, b| a.0.total_cmp(&b.0)).filter(|(much, _)| *much >= MAYBE);
        match best {
            Some((much, o)) => { o.of.push(i); o.sure &= much >= SURE; }
            None => open.push(Open { of: vec![i], sure: true }),
        }
    }
    done.extend(open);
    // put in by hand: with that one, wherever it is now, and then it is sure
    let mut by: BTreeMap<Id, usize> = done.iter().enumerate().flat_map(|(n, o)| o.of.iter().map(move |i| (i.id, n))).collect();
    let mut wait: Vec<&Item> = all.iter().copied().filter(|i| beside(lib, i).is_some()).collect();
    loop {
        let before = wait.len();
        wait.retain(|i| match beside(lib, i).and_then(|w| by.get(&w).copied()) {
            Some(n) => { done[n].of.push(i); by.insert(i.id, n); false }
            None => true,
        });
        if wait.len() == before { break; }
    }
    done.into_iter().filter(|o| o.of.len() > 1).map(|mut o| {
        o.of.sort_by_key(|i| (i.taken, i.id));
        Series { best: best(&o.of, seen), ids: o.of.iter().map(|i| i.id).collect(), sure: o.sure }
    }).collect()
}

/// The one to show for the others: what the person put on top, else a
/// favourite, else an edited one, else the one with the better faces and the
/// sharper picture.
pub fn best(of: &[&Item], seen: &impl Seen) -> Id { best_of(of, seen, |i| i.favourite).unwrap_or_default() }
pub(crate) fn best_of(of: &[&Item], seen: &impl Seen, loved: impl Fn(&Item) -> bool) -> Option<Id> {
    let sharpest = of.iter().filter_map(|i| seen.look(&i.id)).map(|l| l.sharp).fold(0.0, f32::max);
    let score = |i: &Item| {
        let sharp = seen.look(&i.id).map_or(0.0, |l| if sharpest > 0.0 { l.sharp / sharpest } else { 1.0 });
        // a tenth less sharp is no difference a person sees
        let sharp = (sharp / 0.9).min(1.0);
        sharp + seen.faces(&i.id).map_or(0.0, |f| 1.5 * f.open + 0.5 * f.turned - if f.cut { 0.5 } else { 0.0 })
    };
    of.iter().max_by(|a, b| {
        (a.stands().top, loved(a), a.edits.is_some()).cmp(&(b.stands().top, loved(b), b.edits.is_some()))
            .then(score(a).total_cmp(&score(b))).then((b.taken, b.id).cmp(&(a.taken, a.id)))
    }).map(|i| i.id)
}

/// Two entries that may be one picture, to be looked at closer (`same`).
pub type Pair = (Id, Id);

// so far apart at most, in the mean and anywhere, are a picture's looks when
// it is smaller or saved again
const MEAN: f32 = 2.5;
const ANY: u8 = 16;

fn shape(i: &Item) -> f32 { i.width.max(1) as f32 / i.height.max(1) as f32 }
// as of two pictures, never one
fn cannot(a: &Item, b: &Item) -> bool {
    a.media != b.media || (shape(a) / shape(b) - 1.0).abs() > 0.02
    // both say when and with what they were taken, and it was not at once
        || (a.camera.is_some() && b.camera.is_some() && (a.camera != b.camera || a.taken != b.taken))
}

/// Pairs that may be one picture. Photos over the same stored original are
/// not asked about: they are (`copies`).
pub fn pairs(lib: &Library, seen: &impl Seen) -> Vec<Pair> {
    // in the order of their light, one is only put beside those as light
    let mut all: Vec<(f32, &Item, &Look)> = plain(lib).filter_map(|i| seen.look(&i.id).map(|l| (apart(&l.grey, &[0; SIDE * SIDE]), i, l))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let mut out = Vec::new();
    for (n, (light, i, l)) in all.iter().enumerate() {
        for (_, j, m) in all[n + 1..].iter().take_while(|x| x.0 - light <= MEAN) {
            if apart(&l.tint, &m.tint) > MEAN || apart(&l.grey, &m.grey) > MEAN || l.grey.iter().zip(&m.grey).any(|(a, b)| a.abs_diff(*b) > ANY) { continue; }
            if i.content == j.content || cannot(i, j) { continue; }
            out.push((i.id.min(j.id), i.id.max(j.id)));
        }
    }
    out.sort_unstable();
    out
}

/// What a closer look at a pair says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closer { Same, Maybe, Other }

// The most that a part of eight pixels differs, in parts of 255. Measured on
// openly licensed photos: saved again or smaller, mostly under 4.5 and never
// over 8.7; with something the size of an eye changed, never under 4.7. What
// lies between is for the person to look at
const SAME: f32 = 4.5;
const OTHER: f32 = 9.0;

/// Whether two pictures are one, and not two shots of a scene that stood
/// still, by every part of them at the size of the smaller. To be asked of
/// pictures of a screen's size: in a tile a blink is too small to see.
pub fn same(a: &Grey, b: &Grey) -> Closer {
    const PART: usize = 8;
    let (w, h) = if a.w <= b.w { (a.w, a.h.min(b.h)) } else { (b.w, b.h.min(a.h)) };
    if w < PART || h < PART { return Closer::Maybe; }
    let (a, b) = (soft(a, w, h), soft(b, w, h));
    let mut most = 0.0f32;
    for y in (0..=h - PART).step_by(PART) {
        for x in (0..=w - PART).step_by(PART) {
            let off: f32 = (y..y + PART).map(|y| a[y * w + x..][..PART].iter().zip(&b[y * w + x..][..PART]).map(|(a, b)| (a - b).abs()).sum::<f32>()).sum();
            most = most.max(off / (PART * PART) as f32);
            if most > OTHER { return Closer::Other; }
        }
    }
    if most <= SAME { Closer::Same } else { Closer::Maybe }
}

// a picture at another, smaller size, each pixel the mean of what it covers,
// and then of the nine about it: pressing moves single pixels, not these
fn soft(g: &Grey, w: usize, h: usize) -> Vec<f32> {
    let spans = |from: usize, to: usize| -> Vec<Vec<(usize, f32)>> {
        let step = from as f32 / to as f32;
        (0..to).map(|i| {
            let (lo, hi) = (i as f32 * step, ((i + 1) as f32 * step).min(from as f32));
            (lo as usize..(hi.ceil() as usize).min(from)).map(|p| (p, ((p + 1) as f32).min(hi) - (p as f32).max(lo))).filter(|x| x.1 > 0.0).map(|(p, much)| (p, much / (hi - lo))).collect()
        }).collect()
    };
    let (across, down) = (spans(g.w, w), spans(g.h, h));
    let rows: Vec<f32> = (0..g.h).flat_map(|y| across.iter().map(move |s| s.iter().map(|(x, much)| g.at(*x, y) * much).sum())).collect();
    let small: Vec<f32> = down.iter().flat_map(|s| { let rows = &rows; (0..w).map(move |x| s.iter().map(|(y, much)| rows[y * w + x] * much).sum()) }).collect();
    let near = |i: usize, n: usize| [i.saturating_sub(1), i, (i + 1).min(n - 1)];
    (0..w * h).map(|i| near(i / w, h).iter().flat_map(|y| near(i % w, w).map(|x| small[y * w + x])).sum::<f32>() / 9.0).collect()
}

/// The same picture more than once: the one to keep first, and then the rest.
/// `sure` when nothing known of them speaks against it.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies { pub ids: Vec<Id>, pub sure: bool }

/// The better original first: more pixels, less pressed, its own details inside.
fn better(a: &Item, b: &Item) -> std::cmp::Ordering {
    let pixels = |i: &Item| u64::from(i.width) * u64::from(i.height);
    let (pa, pb) = (pixels(a), pixels(b));
    // the same size but for a row or two is no more pixels
    let more = if pa.abs_diff(pb) * 50 <= pa.max(pb) { std::cmp::Ordering::Equal } else { pb.cmp(&pa) };
    more.then(b.camera.is_some().cmp(&a.camera.is_some())).then(b.bytes.cmp(&a.bytes)).then(a.taken.cmp(&b.taken)).then(a.id.cmp(&b.id))
}

/// The copies there are: over one stored original, or a pair that was looked
/// at and is the same (`pairs`, `same`). An edited copy is none of its
/// original: the two are a kind of their own (clean.rs).
pub fn copies(lib: &Library, looked: &BTreeMap<Pair, Closer>) -> Vec<Copies> {
    let all: BTreeMap<Id, &Item> = plain(lib).filter(|i| copy(lib, i).is_none()).map(|i| (i.id, i)).collect();
    let mut by: HashMap<&str, Vec<Id>> = HashMap::new();
    for i in all.values() { by.entry(&i.content).or_default().push(i.id); }
    let mut to: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    let mut join = |a: Id, b: Id| { to.entry(a).or_default().insert(b); to.entry(b).or_default().insert(a); };
    for ids in by.values() { for i in &ids[1..] { join(ids[0], *i); } }
    for (a, b) in looked.iter().filter(|x| *x.1 != Closer::Other).map(|x| x.0) { if all.contains_key(a) && all.contains_key(b) && !cannot(all[a], all[b]) { join(*a, *b); } }
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    for first in to.keys() {
        if seen.contains(first) { continue; }
        let (mut of, mut next) = (vec![], vec![*first]);
        while let Some(i) = next.pop() { if seen.insert(i) { of.push(i); next.extend(to[&i].iter()); } }
        of.sort_by(|a, b| better(all[a], all[b]));
        let keep = all[&of[0]];
        // each is the kept one's own twin, not a twin's twin; and no two that
        // the camera may have taken one after the other within one second
        let twin = |i: &Id| {
            let x = all[i];
            x.content == keep.content || (looked.get(&(x.id.min(keep.id), x.id.max(keep.id))) == Some(&Closer::Same) && !(x.camera.is_some() && keep.camera.is_some() && (x.width, x.height) == (keep.width, keep.height)))
        };
        out.push(Copies { sure: of[1..].iter().all(twin), ids: of });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Stands;
    use crate::library::item;

    // a made-up scene: soft shapes and, in front, a figure that stands at `at`
    fn tile(seed: i32, at: i32, shift: i32, light: i32) -> Vec<u8> {
        (0..256 * 256).flat_map(|i| {
            let (x, y) = (i % 256 + shift, i / 256);
            let cell = |s: i32, k: i32| ((x.div_euclid(s) * 7_919 + seed * 31) ^ (y.div_euclid(s) * 104_729 + k)).wrapping_mul(83_492_791) >> 24 & 63;
            let mut p = [cell(64, 1) * 2 + cell(21, 2), cell(64, 3) * 2 + cell(21, 4), cell(64, 5) * 2 + cell(21, 6)];
            if (x - at).abs() < 14 && (90..200).contains(&y) { p = [210, 60, 40]; }
            p.map(|v| (v + light).clamp(0, 255) as u8)
        }).collect()
    }
    fn grey(rgb: &[u8]) -> Grey { Grey::new(256, 256, rgb.chunks_exact(3).map(|p| ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10) as u8).collect()).unwrap() }
    fn softer(rgb: &[u8]) -> Vec<u8> { (0..rgb.len()).map(|i| { let (a, b) = (i.saturating_sub(6), (i + 6).min(rgb.len() - 1)); ((u32::from(rgb[a]) + u32::from(rgb[i]) + u32::from(rgb[b])) / 3) as u8 }).collect() }
    struct World { lib: Library, looks: HashMap<Id, Look>, tiles: HashMap<Id, Vec<u8>> }
    impl World {
        fn new() -> World { World { lib: Library::default(), looks: HashMap::new(), tiles: HashMap::new() } }
        fn add(&mut self, n: u8, taken: i64, rgb: Vec<u8>) -> &mut Item {
            self.looks.insert([n; 32], Look::of(256, &rgb).unwrap());
            self.tiles.insert([n; 32], rgb);
            let mut i = item(n, taken);
            (i.camera, i.width, i.height, i.bytes) = (Some("X".into()), 4000, 3000, 5_000_000);
            self.lib.add(i).unwrap();
            self.lib.items.get_mut(&hex::encode([n; 32])).unwrap()
        }
        fn series(&self) -> Vec<(Vec<u8>, u8, bool)> { series(&self.lib, &self.looks).into_iter().map(|s| (s.ids.iter().map(|i| i[0]).collect(), s.best[0], s.sure)).collect() }
        fn copies(&self) -> Vec<(Vec<u8>, bool)> {
            let found = pairs(&self.lib, &self.looks).into_iter().map(|p| (p, same(&grey(&self.tiles[&p.0]), &grey(&self.tiles[&p.1])))).collect();
            copies(&self.lib, &found).into_iter().map(|c| (c.ids.iter().map(|i| i[0]).collect(), c.sure)).collect()
        }
        fn facts(&mut self, n: u8, f: impl FnOnce(&mut Stands)) { let i = self.lib.items.get_mut(&hex::encode([n; 32])).unwrap(); let mut x = i.stands(); f(&mut x); i.set_stands(&x); assert_eq!(i.stands(), x); }
    }

    #[test]
    fn shots_of_one_moment_are_a_series_and_two_photos_of_one_beach_are_two() {
        let mut w = World::new();
        w.add(1, 100, tile(1, 60, 0, 0));
        w.add(2, 102, tile(1, 80, 5, 0));
        w.add(3, 105, tile(1, 90, -6, 4));
        // another thing within the same seconds, and the first again later
        w.add(4, 106, tile(9, 60, 0, 0));
        w.add(5, 400, tile(1, 60, 0, 0));
        assert_eq!(w.series().into_iter().map(|s| s.0).collect::<Vec<_>>(), [vec![1, 2, 3]]);
    }

    #[test]
    fn the_sharper_is_on_top_but_a_favourite_an_edited_one_and_the_persons_own_choice_win() {
        let mut w = World::new();
        w.add(1, 100, softer(&tile(1, 60, 0, 0)));
        w.add(2, 101, tile(1, 64, 2, 0));
        w.add(3, 102, softer(&tile(1, 70, 3, 0)));
        assert_eq!(w.series()[0].1, 2);
        w.lib.items.get_mut(&hex::encode([3; 32])).unwrap().edits = Some(crate::recipe::Recipe::default());
        assert_eq!(w.series()[0].1, 3);
        w.lib.favourite(&[1; 32], true).unwrap();
        assert_eq!(w.series()[0].1, 1);
        w.facts(2, |f| f.top = Some(5));
        w.facts(3, |f| f.top = Some(9));
        assert_eq!(w.series()[0].1, 3, "the last one put there");
    }

    #[test]
    fn open_eyes_go_before_a_little_sharper() {
        struct Two(HashMap<Id, Look>);
        impl Seen for Two {
            fn look(&self, id: &Id) -> Option<&Look> { self.0.get(id) }
            fn faces(&self, id: &Id) -> Option<Faces> { Some(Faces { open: if id[0] == 1 { 1.0 } else { 0.0 }, turned: 1.0, cut: false }) }
        }
        let mut w = World::new();
        w.add(1, 100, softer(&tile(1, 60, 0, 0)));
        w.add(2, 101, tile(1, 64, 2, 0));
        assert_eq!(series(&w.lib, &Two(w.looks.clone()))[0].best, [1; 32]);
    }

    #[test]
    fn what_the_person_took_out_or_put_in_stays_so() {
        let mut w = World::new();
        for n in 1..=3 { w.add(n, 100 + i64::from(n), tile(1, 60, 0, 0)); }
        w.add(4, 9_000, tile(5, 60, 0, 0));
        w.facts(2, |f| f.apart = true);
        w.facts(4, |f| f.beside = Some([1; 32]));
        assert_eq!(w.series()[0].0, [1, 3, 4]);
        // beside one that is gone: by itself again
        w.lib.drop_entry(&[1; 32]);
        assert!(w.series().is_empty());
    }

    #[test]
    fn hidden_ones_those_in_trash_and_videos_are_in_no_group() {
        for what in 0..3 {
            let mut w = World::new();
            for n in 1..=3 { w.add(n, 100, tile(1, 60, 0, 0)); }
            let i = w.lib.items.get_mut(&hex::encode([2; 32])).unwrap();
            match what { 0 => i.hidden = true, 1 => i.trashed = Some(5), _ => i.media = 1 }
            i.content = hex::encode([1; 32]);
            assert!(w.series().iter().all(|s| !s.0.contains(&2)) && !w.series().is_empty());
            assert!(w.copies().iter().all(|c| !c.0.contains(&2)) && !w.copies().is_empty());
        }
    }

    #[test]
    fn a_smaller_or_pressed_copy_is_found_and_the_better_original_is_first() {
        let mut w = World::new();
        // sent through a chat: smaller, pressed, its details gone
        let noisy: Vec<u8> = tile(1, 60, 0, 0).iter().enumerate().map(|(i, v)| v.saturating_add((i * 7 % 5) as u8)).collect();
        let i = w.add(1, 9_000, noisy);
        (i.camera, i.width, i.height, i.bytes) = (None, 1600, 1200, 300_000);
        w.add(2, 100, tile(1, 60, 0, 0));
        w.add(3, 500, tile(7, 60, 0, 0));
        assert_eq!(w.copies(), [(vec![2, 1], true)]);
    }

    #[test]
    fn two_shots_of_one_scene_are_no_copies() {
        let mut w = World::new();
        w.add(1, 100, tile(1, 60, 0, 0));
        // the figure moved a little; and one a second later where nothing did
        w.add(2, 100, tile(1, 70, 0, 0));
        w.add(3, 101, tile(1, 60, 0, 0));
        assert!(w.copies().is_empty());
        // nothing moved within one second: it may be either, so it is not sure
        w.add(4, 100, tile(1, 60, 0, 0));
        assert_eq!(w.copies(), [(vec![1, 4], false)]);
    }

    #[test]
    fn a_closer_look_tells_a_copy_from_a_blink() {
        let rgb = tile(1, 60, 0, 0);
        let whole = grey(&rgb);
        let half = Grey::new(128, 128, soft(&whole, 128, 128).iter().map(|v| v.round() as u8).collect()).unwrap();
        assert_ne!(same(&whole, &half), Closer::Other);
        assert_eq!(same(&whole, &whole), Closer::Same);
        let mut blink = rgb.clone();
        for y in 40..50 { for x in 150..160 { for c in 0..3 { blink[3 * (y * 256 + x) + c] ^= 0x60; } } }
        assert_eq!(same(&whole, &grey(&blink)), Closer::Other);
        // a faint one is for the person to look at
        let faint: Vec<u8> = rgb.iter().enumerate().map(|(i, v)| if i / 768 / 16 == 3 { v.saturating_add(7) } else { *v }).collect();
        assert_eq!(same(&whole, &grey(&faint)), Closer::Maybe);
    }

    #[test]
    fn two_views_of_sky_over_land_are_no_series() {
        // the same light and land, and other things standing in it
        let land = |seed: i32, x0: i32| (0..256 * 256).flat_map(|i| {
            let (x, y) = (i % 256 + x0, i / 256);
            let stands = (0..6).any(|n| { let at = (n * 97 + seed * 61).rem_euclid(300); (x - at).abs() < 9 + n && y > 70 + (n * 37 + seed * 13) % 60 && y < 170 });
            if stands { [50, 60, 40] } else if y < 120 { [150 + (y / 4) as u8, 190, 230] } else { [90, 140 - (y / 8) as u8, 60] }
        }).collect::<Vec<u8>>();
        let mut w = World::new();
        w.add(1, 100, land(1, 0));
        w.add(2, 102, land(1, 9));
        w.add(3, 104, land(2, 0));
        w.add(4, 106, land(3, 0));
        assert_eq!(w.series().iter().map(|s| (s.0.clone(), s.2)).collect::<Vec<_>>(), [(vec![1, 2], true)]);
    }

    #[test]
    fn a_twins_twin_is_not_sure() {
        let mut w = World::new();
        for n in 1..=3 { let i = w.add(n, 100, tile(1, 60, 0, 0)); i.camera = None; i.width = 4000 / u32::from(n); i.height = 3000 / u32::from(n); }
        let of = |same: &[(u8, u8)]| copies(&w.lib, &same.iter().map(|(a, b)| (([*a; 32], [*b; 32]), Closer::Same)).collect())[0].sure;
        assert!(of(&[(1, 2), (1, 3)]));
        assert!(!of(&[(1, 2), (2, 3)]));
    }

    #[test]
    fn a_look_reads_back_and_a_hundred_thousand_are_paired_quickly() {
        let l = Look::of(256, &tile(1, 60, 0, 0)).unwrap();
        assert_eq!(Look::read(&l.bytes()), Some(l));
        assert!(Look::of(8, &[0; 192]).is_none() && Look::of(256, &[0; 9]).is_none());
        // every photo another
        let (mut lib, mut looks) = (Library::default(), HashMap::new());
        let mut r = 7u64;
        let mut next = || { r ^= r << 13; r ^= r >> 7; r ^= r << 17; r };
        for n in 0..100_000u32 {
            // three at a time, each minute
            let mut i = item(0, i64::from(n / 3) * 60 + i64::from(n % 3) * 2);
            i.id[..4].copy_from_slice(&n.to_le_bytes());
            i.content = n.to_string();
            let mut b = [0u8; LOOK];
            let light = 60 + next() % 120;
            for v in &mut b[..LOOK - 4] { *v = (light + next() % 60) as u8; }
            looks.insert(i.id, Look::read(&b).unwrap());
            lib.items.insert(hex::encode(i.id), i);
        }
        let t = std::time::Instant::now();
        assert!(pairs(&lib, &looks).is_empty());
        let (a, t) = (t.elapsed(), std::time::Instant::now());
        series(&lib, &looks);
        eprintln!("100,000 photos: pairs {a:?}, series {:?}", t.elapsed());
        assert!(a + t.elapsed() < std::time::Duration::from_secs(60));
    }
}
