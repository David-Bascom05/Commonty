//! Where each photo of a page is, in fractions of the page's shorter side:
//! the same sums as the window's (app/web/screens/photos/collage/cells.js), held together by
//! tests/cells.json.
use crate::model::{Node, Page, Tile};

/// A photo's place. `x`, `y`, `w` and `h` before it is turned about its
/// middle; of the page's shorter side, from its top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub tile: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub turn: f32,
    pub round: f32,
}

// how far each photo of an area is askew, of the most
const ASKEW: [f32; 9] = [-0.8, 0.7, -0.35, 0.9, -0.6, 0.45, -0.9, 0.3, 0.6];

/// No line is dragged nearer to another than this.
pub const LEAST_CELL: f32 = 0.03;

/// Each photo's place, in the order they are drawn, for a page whose width is
/// `aspect` of its height.
pub fn cells(page: &Page, aspect: f32) -> Vec<Cell> {
    let (pw, ph) = (aspect.max(1.0), (1.0 / aspect).max(1.0));
    let mut out = Vec::new();
    if page.free {
        for t in &page.tiles {
            let Some(a) = t.at else { continue };
            out.push(Cell { tile: t.id.clone(), x: a.x * pw - a.w / 2.0, y: a.y * ph - a.h / 2.0, w: a.w, h: a.h, turn: a.turn, round: page.round });
        }
        return out;
    }
    for area in &page.areas {
        let Some(tree) = &area.tree else { continue };
        let (gap, round) = (area.gap.unwrap_or(page.gap), area.round.unwrap_or(page.round));
        let (mut x, mut y, mut w, mut h) = (area.at.x * pw, area.at.y * ph, area.at.w * pw, area.at.h * ph);
        // the page's edge is kept by what touches it
        let (l, t) = (if area.at.x <= 0.0005 { page.edge } else { 0.0 }, if area.at.y <= 0.0005 { page.edge } else { 0.0 });
        let (r, b) = (if area.at.x + area.at.w >= 0.9995 { page.edge } else { 0.0 }, if area.at.y + area.at.h >= 0.9995 { page.edge } else { 0.0 });
        (x, y, w, h) = (x + l, y + t, (w - l - r).max(0.001), (h - t - b).max(0.001));
        // each place gives half a gap on every side; the outer halves are not there
        let mut all = Vec::new();
        divide(tree, (x - gap / 2.0, y - gap / 2.0, w + gap, h + gap), &mut all);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (sin, cos) = area.turn.to_radians().sin_cos();
        for (i, (id, (x, y, w, h))) in all.into_iter().enumerate() {
            let (w, h) = ((w - gap).max(0.001), (h - gap).max(0.001));
            let (dx, dy) = (x + gap / 2.0 + w / 2.0 - cx, y + gap / 2.0 + h / 2.0 - cy);
            let (mx, my) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
            out.push(Cell { tile: id.into(), x: mx - w / 2.0, y: my - h / 2.0, w, h, turn: area.turn + area.askew * ASKEW[i % ASKEW.len()], round });
        }
    }
    out
}

type Box4 = (f32, f32, f32, f32);
pub(crate) fn divide<'a>(n: &'a Node, (x, y, w, h): Box4, out: &mut Vec<(&'a str, Box4)>) {
    match n {
        Node::Tile(t) => out.push((t, (x, y, w, h))),
        Node::Split { across, parts } => {
            let all: f32 = parts.iter().map(|p| p.share).sum();
            let mut at = 0.0;
            for p in parts {
                let s = p.share / all;
                divide(&p.node, if *across { (x + w * at, y, w * s, h) } else { (x, y + h * at, w, h * s) }, out);
                at += s;
            }
        }
    }
}

/// The part of a photo that its place shows, in fractions of it: left, top,
/// width, height. Past 0 or 1 where it is shown smaller than its place. Nobody
/// moved it: as much as fits, round its faces or what the eye goes to.
pub fn view_box(t: &Tile, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (a, c) = (t.aspect(), w / h);
    // what just fills the place
    let (fw, fh) = if c < a { (c / a, 1.0) } else { (1.0, a / c) };
    let (x, y, zoom) = match t.view { Some(v) => (v.x, v.y, v.zoom.max(fw.min(fh))), None => { let (x, y) = eye(t, fw, fh); (x, y, 1.0) } };
    let (vw, vh) = (fw / zoom, fh / zoom);
    // never past an edge, unless it does not reach both
    let hold = |m: f32, v: f32| if v >= 1.0 { 0.5 - v / 2.0 } else { (m - v / 2.0).clamp(0.0, 1.0 - v) };
    (hold(x, vw), hold(y, vh), vw, vh)
}

// the middle of what is shown, `w` by `h` of the photo: all its faces in it,
// as near to the eye's place as that leaves
fn eye(t: &Tile, w: f32, h: f32) -> (f32, f32) {
    let Some(u) = faces(t) else { return t.focus };
    let one = |from: f32, to: f32, size: f32, want: f32| {
        // room for hair and chin is in the faces' boxes already
        if to - from >= size { (from + to) / 2.0 } else { want.clamp(to - size / 2.0, from + size / 2.0) }
    };
    (one(u.0, u.2, w, t.focus.0), one(u.1, u.3, h, t.focus.1))
}

/// Round every face: left, top, right, foot.
pub(crate) fn faces(t: &Tile) -> Option<(f32, f32, f32, f32)> {
    t.faces.iter().map(|f| (f.x, f.y, f.x + f.w, f.y + f.h)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}
