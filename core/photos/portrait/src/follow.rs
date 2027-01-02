//! People followed through a film (photos.md, Portrait: on a video, without
//! flicker). Each picture is looked at by itself, and what was found in one
//! goes with what was found in the next by where it is and how large. Nobody's
//! face is compared with another's: whoever leaves the picture, or is there
//! after a cut, is somebody new.
//!
//! What a model says of a face moves a little from picture to picture though
//! the face does not. So each picture is given what the pictures just before
//! and after it say too: the face's own shape evenly over them, and the way it
//! is turned and placed as it moves through them.
use commonty_photos_core::found::{Area, At, Body, Face, Found, Person};
use std::collections::VecDeque;

/// How many pictures are looked ahead: more than somebody may be missed in and
/// a tool takes to go, or it would begin to go with one who was only missed.
pub const AHEAD: usize = 10;
// how many before and after one have a say in it
const NEAR: usize = 4;
// how many pictures later somebody is still the same
const MISSED: usize = 6;
// each so manieth picture is looked at, and the first after a cut: finding
// takes longer than all else, and between two of them people move evenly
const EVERY: usize = 2;
// how many pictures a tool takes to come and to go with somebody
const FADE: f32 = 4.0;
// how different two pictures in a row are at a cut: of 1, in their small ones
const CUT: f32 = 0.16;
/// The small picture a cut is told by: its sides.
pub const SMALL: (usize, usize) = (16, 12);

/// Somebody in one picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    /// theirs from when they come until they go, from 1; in the first picture from the left
    pub number: u32,
    pub person: Person,
    /// 0 to 1: less as they come and go, for tools that are not to jump
    pub sure: f32,
}

struct Seen { number: u32, person: Person }
struct Shot { at: usize, people: Vec<Seen> }

/// Give it each picture's `Found` in turn; it gives them back `AHEAD` later.
#[derive(Default)]
pub struct Follow { shots: VecDeque<Shot>, given: usize, out: usize, next: u32, last: Option<Vec<f32>>, cuts: Vec<usize>, looks: Vec<usize>, aspect: f32, spans: Vec<(u32, usize, usize)> }

impl Follow {
    /// `aspect` is the film's height by its width.
    pub fn new(aspect: f32) -> Follow { Follow { aspect, ..Follow::default() } }

    /// Whether the next picture, by its small one (`small`), is to be looked at.
    pub fn wants(&self, small: &[f32]) -> bool { self.cut(small) || self.looks.last().is_none_or(|l| self.given - l >= EVERY) }
    fn cut(&self, small: &[f32]) -> bool { self.last.as_ref().is_none_or(|l| l.len() != small.len() || l.iter().zip(small).map(|(a, b)| (a - b).abs()).sum::<f32>() / small.len().max(1) as f32 > CUT) }

    /// The next picture: what was found in it, if it was looked at, and its small one.
    pub fn add(&mut self, found: Option<Found>, small: Vec<f32>) {
        let at = self.given;
        self.given += 1;
        if self.cut(&small) { self.cuts.push(at); }
        self.last = Some(small);
        let Some(found) = found else { return };
        self.looks.push(at);
        let aspect = self.aspect;
        let since = self.cuts.last().copied().unwrap_or(0);
        // who was there last, each where they were seen last
        let mut before: Vec<(u32, &Person)> = Vec::new();
        for s in self.shots.iter().rev().filter(|s| s.at >= since && at - s.at <= MISSED) { for p in &s.people { if !before.iter().any(|b| b.0 == p.number) { before.push((p.number, &p.person)); } } }
        // the nearest pairs first
        let mut pairs: Vec<(f32, usize, u32)> = found.people.iter().enumerate().flat_map(|(i, p)| before.iter().filter_map(move |(n, b)| Some((apart(p, b, aspect)?, i, *n)))).collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut number: Vec<Option<u32>> = vec![None; found.people.len()];
        for (_, i, n) in pairs { if number[i].is_none() && !number.contains(&Some(n)) { number[i] = Some(n); } }
        let people = found.people.into_iter().zip(number).map(|(person, n)| {
            let number = n.unwrap_or_else(|| { self.next += 1; self.next });
            match self.spans.iter_mut().find(|s| s.0 == number) { Some(s) => s.2 = at, None => self.spans.push((number, at, at)) }
            Seen { number, person }
        }).collect();
        self.shots.push_back(Shot { at, people });
    }

    /// Who is in the next picture, once enough after it was seen, or with
    /// `ended` all there is.
    pub fn take(&mut self, ended: bool) -> Option<Vec<Here>> {
        if self.out >= self.given || !ended && self.out + AHEAD >= self.given { return None; }
        let at = self.out;
        self.out += 1;
        let (from, to) = (self.cuts.iter().rev().find(|c| **c <= at).copied().unwrap_or(0), self.cuts.iter().find(|c| **c > at).copied().unwrap_or(usize::MAX));
        let mut out = Vec::new();
        for &(number, first, last) in self.spans.iter().filter(|s| s.1 >= from && s.1 < to) {
            // gone at the first look that did not find them. At the film's ends
            // and at a cut nobody comes or goes: they are there
            let gone = self.looks.iter().find(|l| **l > last && **l < to);
            let came = self.looks.iter().any(|l| *l >= from && *l < first);
            if came && at < first || gone.is_some() && at > last { continue; }
            let near: Vec<(f32, &Person)> = self.shots.iter().filter(|s| s.at >= from && s.at < to && s.at.abs_diff(at) <= NEAR).filter_map(|s| Some((s.at as f32 - at as f32, &s.people.iter().find(|p| p.number == number)?.person))).collect();
            let Some(person) = even(&near, self.aspect) else { continue };
            let come = if came { (at - first + 1) as f32 / FADE } else { 1.0 };
            let go = gone.map_or(1.0, |_| (last - at + 1) as f32 / FADE);
            out.push(Here { number, person, sure: come.min(go).clamp(0.0, 1.0) });
        }
        while self.shots.front().is_some_and(|s| s.at + NEAR.max(MISSED) < self.out) { self.shots.pop_front(); }
        let keep = self.out.saturating_sub(NEAR.max(MISSED) + EVERY);
        self.spans.retain(|s| s.2 >= keep);
        self.looks.retain(|l| *l >= keep);
        if let Some(c) = self.cuts.iter().rposition(|c| *c <= keep) { self.cuts.drain(..c); }
        Some(out)
    }
}

/// A picture made small and grey, for telling a cut.
pub fn small(w: usize, h: usize, rgb: &[u8]) -> Vec<f32> {
    let (sw, sh) = SMALL;
    (0..sw * sh).map(|i| {
        let (x, y) = (i % sw, i / sw);
        let (mut sum, mut n) = (0.0, 0.0);
        for j in 0..4 { for k in 0..4 {
            let (px, py) = ((x * 4 + k) * w / (sw * 4), (y * 4 + j) * h / (sh * 4));
            if let Some(p) = rgb.get((py * w + px) * 3..(py * w + px) * 3 + 3) { sum += f32::from(p[0]) * 0.3 + f32::from(p[1]) * 0.6 + f32::from(p[2]) * 0.1; n += 255.0; }
        } }
        if n > 0.0 { sum / n } else { 0.0 }
    }).collect()
}

// a face's middle and how large, or a trunk's
fn place(p: &Person, aspect: f32) -> Option<(f32, f32, f32, bool)> {
    let of = |a: &[At]| { let n = a.len() as f32; let m = a.iter().fold((0.0, 0.0), |m, p| (m.0 + p.x / n, m.1 + p.y * aspect / n)); let r = a.iter().map(|p| (p.x - m.0).hypot(p.y * aspect - m.1)).sum::<f32>() / n; (m.0, m.1, r) };
    if let Some(f) = &p.face { let (x, y, r) = of(&f.at); return Some((x, y, r, true)); }
    let b = p.body.as_ref()?;
    let (x, y, r) = of(&[b.at[11], b.at[12], b.at[23], b.at[24]]);
    Some((x, y, r, false))
}
// how far two are from being one: None where they can't be
fn apart(a: &Person, b: &Person, aspect: f32) -> Option<f32> {
    let ((ax, ay, ar, af), (bx, by, br, bf)) = (place(a, aspect)?, place(b, aspect)?);
    // one turned away is known by the body, as far as both have one
    if af != bf { return match (&a.body, &b.body) { (Some(x), Some(y)) => { let only = |b: &Body| Person { face: None, body: Some(b.clone()) }; apart(&only(x), &only(y), aspect) } _ => None }; }
    let (far, size) = ((ax - bx).hypot(ay - by) / br.max(1e-4), ar / br.max(1e-4));
    (far < 1.2 && (0.6..1.7).contains(&size)).then(|| far + size.ln().abs())
}

// what those near in time say of one picture
fn even(near: &[(f32, &Person)], aspect: f32) -> Option<Person> {
    // (a part that both the last look and the next one miss is not there)
    let held = |has: &dyn Fn(&Person) -> bool| {
        let side = |on: &dyn Fn(f32) -> bool| { let mut of = near.iter().filter(|n| on(n.0)).peekable(); of.peek().is_none() || of.any(|n| has(n.1)) };
        near.iter().any(|n| has(n.1)) && side(&|t| t <= 0.0) && side(&|t| t >= 0.0)
    };
    let face = held(&|p| p.face.is_some()).then(|| {
        let all: Vec<(f32, &Face)> = near.iter().filter_map(|n| Some((n.0, n.1.face.as_ref()?))).collect();
        let at = points(&all.iter().map(|(t, f)| (*t, &f.at[..])).collect::<Vec<_>>(), aspect, true);
        Face { at, round: area(&all.iter().map(|(t, f)| (*t, &f.round)).collect::<Vec<_>>()) }
    });
    let body = held(&|p| p.body.is_some()).then(|| {
        let all: Vec<(f32, &Body)> = near.iter().filter_map(|n| Some((n.0, n.1.body.as_ref()?))).collect();
        let at = points(&all.iter().map(|(t, b)| (*t, &b.at[..])).collect::<Vec<_>>(), aspect, false);
        let seen = (0..all[0].1.seen.len()).map(|i| fit(all.iter().map(|(t, b)| (*t, b.seen[i])), 2.0, false).clamp(0.0, 1.0)).collect();
        Body { at, seen, round: area(&all.iter().map(|(t, b)| (*t, &b.round)).collect::<Vec<_>>()) }
    });
    (face.is_some() || body.is_some()).then_some(Person { face, body })
}

// some numbers at times, as they are at 0: a line through them, or a bow, the
// nearer ones counting more
fn fit(of: impl Iterator<Item = (f32, f32)>, wide: f32, bow: bool) -> f32 {
    let (mut m, mut v) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
    for (t, y) in of {
        let w = f64::from((-0.5 * (t / wide).powi(2)).exp());
        let t = f64::from(t);
        let b = [1.0, t, t * t];
        for i in 0..3 { for j in 0..3 { m[i][j] += w * b[i] * b[j]; } v[i] += w * b[i] * f64::from(y); }
    }
    // (too few times for a line, or for a bow: a little is added against that)
    let n = if bow { 3 } else { 2 };
    for (i, row) in m.iter_mut().enumerate().skip(1) { row[i] += 1e-3; }
    for i in 0..n { for j in i + 1..n { let k = m[j][i] / m[i][i]; for c in i..n { m[j][c] -= k * m[i][c]; } v[j] -= k * v[i]; } }
    for i in (0..n).rev() { for j in i + 1..n { v[i] -= m[i][j] * v[j]; } v[i] /= m[i][i]; }
    v[0] as f32
}

// where a set of points is, how it is turned and how large
#[derive(Clone, Copy)]
struct Pose { x: f32, y: f32, c: f32, s: f32 }
impl Pose {
    // from points to others of the same order: the nearest turn, size and place
    fn of(from: &[(f32, f32)], to: &[(f32, f32)]) -> Pose {
        let n = to.len() as f32;
        let m = to.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
        let (mut a, mut b, mut l) = (0.0, 0.0, 1e-12);
        for (p, q) in from.iter().zip(to) { let q = (q.0 - m.0, q.1 - m.1); a += p.0 * q.0 + p.1 * q.1; b += p.0 * q.1 - p.1 * q.0; l += p.0 * p.0 + p.1 * p.1; }
        Pose { x: m.0, y: m.1, c: a / l, s: b / l }
    }
    fn on(&self, p: (f32, f32)) -> (f32, f32) { (self.x + p.0 * self.c - p.1 * self.s, self.y + p.0 * self.s + p.1 * self.c) }
    fn back(&self, p: (f32, f32)) -> (f32, f32) { let (x, y, l) = (p.0 - self.x, p.1 - self.y, (self.c * self.c + self.s * self.s).max(1e-12)); ((x * self.c + y * self.s) / l, (y * self.c - x * self.s) / l) }
}

fn points(near: &[(f32, &[At])], aspect: f32, face: bool) -> Vec<At> {
    let all: Vec<(f32, Vec<(f32, f32)>)> = near.iter().map(|(t, a)| (*t, a.iter().map(|p| (p.x, p.y * aspect)).collect())).collect();
    // the one nearest in time, with its middle at 0, is what the others are laid on
    let mid = &all.iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).map(|a| a.1.clone()).unwrap_or_default();
    let n = mid.len() as f32;
    let m = mid.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
    let like: Vec<(f32, f32)> = mid.iter().map(|p| (p.0 - m.0, p.1 - m.1)).collect();
    let size = like.iter().map(|p| p.0.hypot(p.1)).sum::<f32>() / n;
    type Posed = (f32, Pose, Vec<(f32, f32)>);
    let posed: Vec<Posed> = all.iter().map(|(t, a)| { let q = Pose::of(&like, a); (*t, q, a.iter().map(|p| q.back(*p)).collect()) }).collect();
    let pose = |f: fn(&Pose) -> f32| fit(posed.iter().map(|(t, q, _)| (*t, f(q))), 1.8, true);
    let pose = Pose { x: pose(|q| q.x), y: pose(|q| q.y), c: pose(|q| q.c), s: pose(|q| q.s) };
    let now = posed.iter().find(|p| p.0 == 0.0);
    // a face's own shape changes only as an eye shuts or a mouth opens; limbs go their own ways
    let (wide, still, moved) = if face { (2.2, 0.010, 0.035) } else { (1.5, 0.02, 0.08) };
    (0..mid.len()).map(|i| {
        let one = |f: fn(&(f32, f32)) -> f32| fit(posed.iter().map(|(t, _, a)| (*t, f(&a[i]))), wide, false);
        let mut p = (one(|p| p.0), one(|p| p.1));
        // what really moves, and quickly, is where it is now
        if let Some((_, _, a)) = now { let d = (a[i].0 - p.0, a[i].1 - p.1); let t = ((d.0.hypot(d.1) / size - still) / (moved - still)).clamp(0.0, 1.0); p = (p.0 + d.0 * t, p.1 + d.1 * t); }
        let q = pose.on(p);
        At { x: q.0.clamp(-1.0, 2.0), y: (q.1 / aspect).clamp(-1.0, 2.0) }
    }).collect()
}

// the parts round somebody: their square goes with them, so each of its cells
// is about the same part of them in every picture
fn area(near: &[(f32, &Area)]) -> Area {
    let pose = |f: fn(&Area) -> f32| fit(near.iter().map(|(t, a)| (*t, f(a))), 1.8, true);
    let mid = near.iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs())).map(|a| a.1);
    let Some(mid) = mid else { unreachable!("a person seen nowhere") };
    // (a turn is counted from the nearest one's, or it jumps at half a turn)
    let turn = mid.turn + fit(near.iter().map(|(t, a)| (*t, { let d = a.turn - mid.turn; d - (d / std::f32::consts::TAU).round() * std::f32::consts::TAU })), 1.8, true);
    let (mut sum, mut all) = (vec![0.0f32; mid.parts.len()], 0.0);
    for (t, a) in near.iter().filter(|(t, a)| t.abs() <= 2.0 && a.side == mid.side || std::ptr::eq(*a, mid)) {
        let w = (-0.5 * (t / 1.2).powi(2)).exp();
        all += w;
        for (s, v) in sum.iter_mut().zip(&a.parts) { *s += w * f32::from(*v); }
    }
    Area { mid: At { x: pose(|a| a.mid.x).clamp(-1.0, 2.0), y: pose(|a| a.mid.y).clamp(-1.0, 2.0) }, half: pose(|a| a.half).clamp(1e-3, 4.0), turn: turn.clamp(-7.0, 7.0), side: mid.side, parts: sum.iter().map(|s| (s / all).round().clamp(0.0, 15.0) as u8).collect() }
}
