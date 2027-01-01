//! Finding the faces, putting each straight, and its numbers
use crate::models::Wants;
use crate::picture::{Halves, Map, Picture};
use crate::{own, Face, Faces, Likeness, Place};
use commonty_ai_engine::graph::Graph;
use commonty_ai_engine::net::{Net, Out};
use commonty_ai_engine::onnx;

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

type At = (f32, f32);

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

/// The networks, ready: what finds faces, what finds their points, and what makes their numbers
pub struct Ready {
    id: String,
    likeness: Option<Likeness>,
    wants: Wants,
    threads: u32,
    finder: Graph,
    /// made for the shape of picture last seen: turned pictures come mixed with others
    shapes: Vec<((usize, usize), Net)>,
    points: Net,
    numbers: Net,
}

impl Ready {
    /// From the files' bytes, each of them checked against its hash, or a person's own. `id`: that file's hash.
    /// `known`: what a model of Commonty's list wants and means; None: a person's own, which is asked itself
    pub fn open(id: &str, finder: &[u8], points: &[u8], numbers: &[u8], known: Option<(Wants, Likeness)>, threads: u32) -> Result<Ready, String> {
        let (finder, file) = (onnx::read(finder)?, onnx::read(numbers)?);
        let points = Net::open(&onnx::read(points)?, [1, MESH, MESH, 3], threads)?;
        let (wants, likeness) = match known {
            Some((w, l)) => (w, Some(l)),
            None => (own::wants(&file), own::likeness(&file.said)),
        };
        let mut numbers = Net::open(&file, [1, 3, STRAIGHT, STRAIGHT], threads)?;
        // what it makes of a grey square: one row of numbers, and not too many
        let grey = numbers.run(&vec![(127.0 - wants.less) / wants.over; 3 * STRAIGHT * STRAIGHT])?;
        match grey.as_slice() {
            [(_, shape, _)] if (32..=2048).contains(&shape.iter().product::<usize>()) => {}
            _ => return Err("this model does not turn a face into numbers".into()),
        }
        Ok(Ready { id: id.into(), likeness, wants, threads, finder, shapes: Vec::new(), points, numbers })
    }

    fn find(&mut self, picture: &Picture, halves: &Halves) -> Result<Vec<Box4>, String> {
        let (w, h) = picture.size();
        let scale = w.max(h) as f32 / SHOWN as f32;
        let side = |n: usize| ((n as f32 / scale).round() as usize).next_multiple_of(32).clamp(32, SHOWN);
        let shape = (side(w), side(h));
        if let Some(i) = self.shapes.iter().position(|s| s.0 == shape) {
            let last = self.shapes.remove(i);
            self.shapes.push(last);
        } else {
            let net = Net::open(&self.finder, [1, 3, shape.1, shape.0], self.threads)?;
            if self.shapes.len() == 4 {
                self.shapes.remove(0);
            }
            self.shapes.push((shape, net));
        }
        let mut input = vec![0.0; 3 * shape.0 * shape.1];
        let map = Map { a: scale, b: 0.0, x: 0.0, y: 0.0 };
        halves.cut(map, shape.0, shape.1, |c, i, v| input[c * shape.0 * shape.1 + i] = (v - 127.5) / 128.0);
        let out = self.shapes.last_mut().ok_or("no finder")?.1.run(&input)?;
        let mut found = boxes(&out, shape.0, shape.1)?;
        for b in &mut found {
            for v in [&mut b.l, &mut b.t, &mut b.r, &mut b.b] {
                *v *= scale;
            }
        }
        Ok(found)
    }

    /// The five points of the face in `b`, in the picture's pixels; None: on a second look it is no face
    fn five(&mut self, halves: &Halves, b: &Box4) -> Result<Option<[At; 5]>, String> {
        let (x, y) = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
        let (mut x, mut y, mut scale, mut turn) = (x, y, (b.r - b.l).max(b.b - b.t) * ROUND / MESH as f32, 0.0f32);
        for again in [true, false] {
            let map = Map::about(x, y, scale, turn, MESH as f32 / 2.0);
            let mut input = vec![0.0; MESH * MESH * 3];
            halves.cut(map, MESH, MESH, |c, i, v| input[i * 3 + c] = v / 255.0);
            let out = self.points.run(&input)?;
            let [(_, _, points), (_, _, there), ..] = out.as_slice() else { return Err("points of another kind".into()) };
            let (points, [there]) = (points.as_chunks::<3>().0, there.as_slice()) else { return Err("points of another kind".into()) };
            if points.len() != 478 || there.is_nan() || *there < 0.0 || points.iter().flatten().any(|v| !v.is_finite()) {
                return Ok(None);
            }
            let at = |i: usize| map.of((points[i][0], points[i][1]));
            let five = POINTS.map(at);
            let angle = (five[1].1 - five[0].1).atan2(five[1].0 - five[0].0);
            // the network knows faces that are upright: one that leans is looked at again, put upright
            if !again || (angle - turn).abs() < 0.35 {
                return Ok(Some(five));
            }
            let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for i in 0..468 {
                let p = at(i);
                (l, t, r, b) = (l.min(p.0), t.min(p.1), r.max(p.0), b.max(p.1));
            }
            (x, y, scale, turn) = ((l + r) / 2.0, (t + b) / 2.0, (r - l).max(b - t) * ROUND / MESH as f32, angle);
        }
        Ok(None)
    }

    fn numbers(&mut self, halves: &Halves, five: &[At; 5]) -> Result<Option<Vec<f32>>, String> {
        let Some(map) = straight(five, &PLACES) else { return Ok(None) };
        let (n, w) = (STRAIGHT * STRAIGHT, self.wants);
        let mut input = vec![0.0; 3 * n];
        halves.cut(map, STRAIGHT, STRAIGHT, |c, i, v| input[if w.red_first { c } else { 2 - c } * n + i] = (v - w.less) / w.over);
        let out = self.numbers.run(&input)?;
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
        let (w, h) = (picture.size().0 as f32, picture.size().1 as f32);
        let mut out = Vec::new();
        for b in self.find(picture, &halves)? {
            let size = (b.r - b.l).max(b.b - b.t);
            if size < LEAST {
                continue;
            }
            let Some(five) = self.five(&halves, &b)? else { continue };
            let Some(numbers) = self.numbers(&halves, &five)? else { continue };
            let clear = ((size - LEAST) / 56.0).clamp(0.05, 1.0) * (1.5 - turned(&five)).clamp(0.05, 1.0);
            let (l, t, r, d) = (b.l.clamp(0.0, w), b.t.clamp(0.0, h), b.r.clamp(0.0, w), b.b.clamp(0.0, h));
            out.push(Face { place: Place { x: l / w, y: t / h, w: (r - l) / w, h: (d - t) / h }, sure: b.sure, clear, numbers });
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
