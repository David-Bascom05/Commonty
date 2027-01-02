//! Finding the faces, putting each straight, and its numbers
use crate::models::Wants;
use crate::picture::{Halves, Map, Picture};
use crate::{own, Face, Faces, Likeness, Place};
use commonty_ai_engine::graph::Graph;
use commonty_ai_engine::net::{Net, Out};
use commonty_ai_engine::onnx;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const STOPPED: &str = "stopped";
/// The longest side of what the finder is shown: more finds smaller faces, and takes as much longer
const SHOWN: usize = 640;
const SURE: f32 = 0.5;
/// Two boxes this much on each other are one face
const SAME: f32 = 0.4;
/// The most faces of one picture: a crowd's are nobody the person knows
pub const MOST: usize = 64;
/// A face smaller than this in the picture (its box, in pixels) has too little in it
const LEAST: f32 = 24.0;
/// The points' network: its side, and how much larger than the face what it is shown
const MESH: usize = 256;
const ROUND: f32 = 1.5;
/// A face put straight, and where its eyes, nose and corners of the mouth then are: what the networks that
/// compare faces were all made with (ArcFace's own places)
const STRAIGHT: usize = 112;
const PLACES: [(f32, f32); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];
/// Those five among the mesh's points, as they lie in the picture from left to right
const POINTS: [usize; 5] = [468, 473, 1, 61, 291];

/// A place in the picture's pixels
pub type At = (f32, f32);

/// The turn and the size that bring `from` nearest to `to` (least squares), from a place of `to` to one of `from`
fn straight(from: &[At; 5], to: &[At; 5]) -> Option<Map> {
    let mid = |p: &[At; 5]| (p.iter().map(|p| p.0).sum::<f32>() / 5.0, p.iter().map(|p| p.1).sum::<f32>() / 5.0);
    let (f, t) = (mid(from), mid(to));
    let (mut a, mut b, mut all) = (0.0, 0.0, 0.0);
    for (p, q) in from.iter().zip(to) {
        let ((px, py), (qx, qy)) = ((p.0 - f.0, p.1 - f.1), (q.0 - t.0, q.1 - t.1));
        a += qx * px + qy * py;
        b += qx * py - qy * px;
        all += qx * qx + qy * qy;
    }
    let (a, b) = (a / all, b / all);
    // all five on one place, or not numbers: no face
    (a.hypot(b) > 0.02 && a.is_finite() && b.is_finite()).then_some(Map { a, b, x: f.0 - a * t.0 + b * t.1, y: f.1 - b * t.0 - a * t.1 })
}

/// How far the nose is from the middle of the eyes, in parts of their distance: 0 looking here, above 1 from the side
fn turned(p: &[At; 5]) -> f32 {
    let (ex, ey) = (p[1].0 - p[0].0, p[1].1 - p[0].1);
    let (mx, my) = ((p[0].0 + p[1].0) / 2.0, (p[0].1 + p[1].1) / 2.0);
    let long = (ex * ex + ey * ey).max(1e-6);
    (2.0 * ((p[2].0 - mx) * ex + (p[2].1 - my) * ey) / long).abs()
}

struct Box4 {
    sure: f32,
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

fn named<'a>(out: &'a [Out], name: &str) -> Result<&'a [f32], String> {
    out.iter().find(|o| o.0 == name).map(|o| o.2.as_slice()).ok_or_else(|| "a finder of another kind".into())
}

/// The finder's boxes, in its own pixels: SCRFD's, two at each place of three nets
fn boxes(out: &[Out], w: usize, h: usize) -> Result<Vec<Box4>, String> {
    let mut all = Vec::new();
    for step in [8, 16, 32] {
        let (sure, sides) = (named(out, &format!("score_{step}"))?, named(out, &format!("bbox_{step}"))?);
        let (across, down) = (w / step, h / step);
        if sure.len() != across * down * 2 || sides.len() != sure.len() * 4 {
            return Err("a finder of another kind".into());
        }
        for (i, (s, d)) in sure.iter().zip(sides.as_chunks::<4>().0).enumerate() {
            if *s >= SURE && d.iter().all(|d| d.is_finite()) {
                let (x, y, k) = (((i / 2) % across * step) as f32, ((i / 2) / across * step) as f32, step as f32);
                all.push(Box4 { sure: s.min(1.0), l: x - d[0] * k, t: y - d[1] * k, r: x + d[2] * k, b: y + d[3] * k });
            }
        }
    }
    all.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    let mut out: Vec<Box4> = Vec::new();
    let place = |b: &Box4| Place { x: b.l, y: b.t, w: b.r - b.l, h: b.b - b.t };
    for b in all.into_iter().take(4096) {
        if b.r > b.l && b.b > b.t && out.iter().all(|o| place(o).shared(&place(&b)) < SAME) {
            out.push(b);
            if out.len() == MOST {
                break;
            }
        }
    }
    Ok(out)
}

/// A face as it lies in a picture
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub place: Place,
    /// how sure the finder is that it is a face, 0 to 1
    pub sure: f32,
    /// its larger side, in the picture's pixels
    pub size: f32,
    /// Face Mesh's 478 points in the picture's pixels, some past its edge: 468 to 472 are the iris that is left in
    /// the picture, its middle first, 473 to 477 the other
    pub points: Vec<At>,
}

impl Found {
    fn five(&self) -> [At; 5] {
        POINTS.map(|i| self.points[i])
    }
}

/// How well a face's points are to be found
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Points {
    /// well enough to put it straight: one look, and a second when it leans
    Near,
    /// well enough to draw on it: the square round the face is cut again from its points until it rests
    Resting,
}

/// How far the square may still move, in parts of its side, and how often it is cut
const RESTS: f32 = 0.03;
const ROUNDS: usize = 5;

/// Where faces are, with their points. It compares nobody, and has no model that could
pub struct Finder {
    threads: u32,
    stop: Arc<AtomicBool>,
    finder: Graph,
    /// made for the shape of picture last seen: turned pictures come mixed with others
    shapes: Vec<((usize, usize), Net)>,
    points: Net,
}

impl Finder {
    /// From the files' bytes, each checked against its hash
    pub fn open(finder: &[u8], points: &[u8], threads: u32) -> Result<Finder, String> {
        Finder::until(finder, points, threads, Arc::default())
    }

    /// As `open`; a look ends with an error soon after `stop` is raised
    pub fn until(finder: &[u8], points: &[u8], threads: u32, stop: Arc<AtomicBool>) -> Result<Finder, String> {
        let points = Net::open(onnx::read(points)?, [1, MESH, MESH, 3], threads, stop.clone())?.of_one_size();
        Ok(Finder { threads, stop, finder: onnx::read(finder)?, shapes: Vec::new(), points })
    }

    pub fn look(&mut self, picture: &Picture, points: Points) -> Result<Vec<Found>, String> {
        self.within(picture, &Halves::of(picture), points)
    }

    fn within(&mut self, picture: &Picture, halves: &Halves, how: Points) -> Result<Vec<Found>, String> {
        let (w, h) = (picture.size().0 as f32, picture.size().1 as f32);
        let mut out = Vec::new();
        for b in self.boxes(picture, halves)? {
            let size = (b.r - b.l).max(b.b - b.t);
            if size < LEAST {
                continue;
            }
            let Some(points) = self.mesh(halves, &b, how)? else { continue };
            let (l, t, r, d) = (b.l.clamp(0.0, w), b.t.clamp(0.0, h), b.r.clamp(0.0, w), b.b.clamp(0.0, h));
            out.push(Found { place: Place { x: l / w, y: t / h, w: (r - l) / w, h: (d - t) / h }, sure: b.sure, size, points });
        }
        Ok(out)
    }

    fn boxes(&mut self, picture: &Picture, halves: &Halves) -> Result<Vec<Box4>, String> {
        let (w, h) = picture.size();
        let scale = w.max(h) as f32 / SHOWN as f32;
        let side = |n: usize| ((n as f32 / scale).round() as usize).next_multiple_of(32).clamp(32, SHOWN);
        let shape = (side(w), side(h));
        if let Some(i) = self.shapes.iter().position(|s| s.0 == shape) {
            let last = self.shapes.remove(i);
            self.shapes.push(last);
        } else {
            let net = Net::open(self.finder.clone(), [1, 3, shape.1, shape.0], self.threads, self.stop.clone())?;
            if self.shapes.len() == 4 {
                self.shapes.remove(0);
            }
            self.shapes.push((shape, net));
        }
        let mut input = vec![0.0; 3 * shape.0 * shape.1];
        let map = Map { a: scale, b: 0.0, x: 0.0, y: 0.0 };
        halves.cut(map, shape.0, shape.1, |c, i, v| input[c * shape.0 * shape.1 + i] = (v - 127.5) / 128.0);
        let out = self.shapes.last_mut().ok_or("no finder")?.1.run(&input)?.ok_or(STOPPED)?;
        let mut found = boxes(&out, shape.0, shape.1)?;
        for b in &mut found {
            for v in [&mut b.l, &mut b.t, &mut b.r, &mut b.b] {
                *v *= scale;
            }
        }
        Ok(found)
    }

    /// The points of the face in `b`; None: on a second look it is no face
    fn mesh(&mut self, halves: &Halves, b: &Box4, how: Points) -> Result<Option<Vec<At>>, String> {
        let (mut x, mut y, mut turn) = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 0.0f32);
        let mut scale = (b.r - b.l).max(b.b - b.t) * ROUND / MESH as f32;
        let most = if how == Points::Near { 2 } else { ROUNDS };
        for round in 1..=most {
            let map = Map::about(x, y, scale, turn, MESH as f32 / 2.0);
            let mut input = vec![0.0; MESH * MESH * 3];
            halves.cut(map, MESH, MESH, |c, i, v| input[i * 3 + c] = v / 255.0);
            let out = self.points.run(&input)?.ok_or(STOPPED)?;
            let [(_, _, points), (_, _, there), ..] = out.as_slice() else { return Err("points of another kind".into()) };
            let (points, [there]) = (points.as_chunks::<3>().0, there.as_slice()) else { return Err("points of another kind".into()) };
            if points.len() != 478 || there.is_nan() || *there < 0.0 || points.iter().flatten().any(|v| !v.is_finite()) {
                return Ok(None);
            }
            let points: Vec<At> = points.iter().map(|p| map.of((p[0], p[1]))).collect();
            let (one, two) = (points[POINTS[0]], points[POINTS[1]]);
            let angle = (two.1 - one.1).atan2(two.0 - one.0);
            let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &points[..468] {
                (l, t, r, b) = (l.min(p.0), t.min(p.1), r.max(p.0), b.max(p.1));
            }
            let to = ((l + r) / 2.0, (t + b) / 2.0, (r - l).max(b - t) * ROUND / MESH as f32);
            // the network knows faces that are upright: one that leans is looked at again, put upright
            let leans = (angle - turn).sin().abs() >= 0.35 || (angle - turn).cos() < 0.0;
            let moved = (to.0 - x).abs().max((to.1 - y).abs()).max((to.2 - scale).abs() * MESH as f32) / (scale * MESH as f32);
            let rests = moved < RESTS && (angle - turn).sin().abs() < RESTS;
            if round == most || if how == Points::Near { !leans } else { rests && !leans } {
                return Ok(Some(points));
            }
            (x, y, scale, turn) = (to.0, to.1, to.2, angle);
        }
        Ok(None)
    }
}

/// The networks, ready: what finds faces and their points, and what makes their numbers
pub struct Ready {
    id: String,
    likeness: Option<Likeness>,
    wants: Wants,
    finder: Finder,
    numbers: Net,
}

impl Ready {
    /// From the files' bytes, each of them checked against its hash, or a person's own. `id`: that file's hash.
    /// `known`: what a model of Commonty's list wants and means; None: a person's own, which is asked itself.
    /// A look ends with an error soon after `stop` is raised
    pub fn open(id: &str, finder: &[u8], points: &[u8], numbers: Vec<u8>, known: Option<(Wants, Likeness)>, threads: u32, stop: Arc<AtomicBool>) -> Result<Ready, String> {
        let finder = Finder::until(finder, points, threads, stop.clone())?;
        let file = onnx::read(&numbers)?;
        // (as large as the model)
        drop(numbers);
        let (wants, likeness) = match known {
            Some((w, l)) => (w, Some(l)),
            None => (own::wants(&file), own::likeness(&file.said)),
        };
        let mut numbers = Net::open(file, [1, 3, STRAIGHT, STRAIGHT], threads, stop)?.of_one_size();
        // what it makes of a grey square: one row of numbers, and not too many
        let grey = numbers.run(&vec![(127.0 - wants.less) / wants.over; 3 * STRAIGHT * STRAIGHT])?.ok_or(STOPPED)?;
        match grey.as_slice() {
            [(_, shape, _)] if (32..=2048).contains(&shape.iter().product::<usize>()) => {}
            _ => return Err("this model does not turn a face into numbers".into()),
        }
        Ok(Ready { id: id.into(), likeness, wants, finder, numbers })
    }

    fn numbers(&mut self, halves: &Halves, five: &[At; 5]) -> Result<Option<Vec<f32>>, String> {
        let Some(map) = straight(five, &PLACES) else { return Ok(None) };
        let (n, w) = (STRAIGHT * STRAIGHT, self.wants);
        let mut input = vec![0.0; 3 * n];
        halves.cut(map, STRAIGHT, STRAIGHT, |c, i, v| input[if w.red_first { c } else { 2 - c } * n + i] = (v - w.less) / w.over);
        let out = self.numbers.run(&input)?.ok_or(STOPPED)?;
        let mut v = out.into_iter().next().ok_or("no numbers")?.2;
        let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !long.is_finite() || long < 1e-6 {
            return Ok(None);
        }
        v.iter_mut().for_each(|x| *x /= long);
        Ok(Some(v))
    }
}

impl Faces for Ready {
    fn id(&self) -> &str {
        &self.id
    }
    fn likeness(&self) -> Option<Likeness> {
        self.likeness
    }
    fn look(&mut self, picture: &Picture) -> Result<Vec<Face>, String> {
        let halves = Halves::of(picture);
        let mut out = Vec::new();
        for f in self.finder.within(picture, &halves, Points::Near)? {
            let five = f.five();
            let Some(numbers) = self.numbers(&halves, &five)? else { continue };
            let clear = ((f.size - LEAST) / 56.0).clamp(0.05, 1.0) * (1.5 - turned(&five)).clamp(0.05, 1.0);
            out.push(Face { place: f.place, sure: f.sure, clear, numbers });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_that_leans_is_put_straight() {
        // the five places turned, made larger and moved are found back where they were
        let map = Map::about(300.0, 200.0, 2.5, 0.6, 56.0);
        let m = straight(&PLACES.map(|p| map.of(p)), &PLACES).unwrap();
        assert!((m.a - map.a).abs() < 1e-3 && (m.b - map.b).abs() < 1e-3 && (m.x - map.x).abs() < 0.05 && (m.y - map.y).abs() < 0.05, "{m:?} {map:?}");
        assert!(straight(&[(5.0, 5.0); 5], &PLACES).is_none());
        assert!(straight(&[(f32::NAN, 5.0); 5], &PLACES).is_none());
    }

    #[test]
    fn a_face_from_the_side_is_told_from_one_looking_here() {
        assert!(turned(&PLACES) < 0.1);
        let mut side = PLACES;
        side[2].0 += 25.0;
        assert!(turned(&side) > 1.2);
    }

    #[test]
    fn two_boxes_on_one_face_are_one() {
        let (w, h) = (64, 64);
        let mut out: Vec<Out> = Vec::new();
        for step in [8usize, 16, 32] {
            let n = (w / step) * (h / step) * 2;
            let mut sure = vec![0.0; n];
            if step == 8 {
                // the two at one place, and the one beside it
                (sure[36], sure[37], sure[38]) = (0.9, 0.8, 0.7);
            }
            out.push((format!("score_{step}"), vec![1, n, 1], sure));
            out.push((format!("bbox_{step}"), vec![1, n, 4], vec![2.0; n * 4]));
        }
        let b = boxes(&out, w, h).unwrap();
        assert_eq!((b.len(), b[0].sure, b[0].l, b[0].t), (1, 0.9, 0.0, 0.0));
        out.remove(0);
        assert!(boxes(&out, w, h).is_err(), "a finder that says something else");
    }
}
