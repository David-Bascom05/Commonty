//! Photos find their places by themselves (photos.md, Collages: "Arranging is
//! done well by itself"). A place is divided by lines, side by side or one
//! over another, so that nothing overlaps and nothing is left over; the sums
//! give each division the shares at which every photo keeps its own shape as
//! nearly as the whole allows. Of many divisions the one is taken that cuts
//! least, never a face if it can be helped, gives the better photos more
//! room, and puts colours that go together beside each other.
//!
//! The idea of dividing by lines with shapes that add up is Atkins' (Blocked
//! Recursive Image Composition, 2008); the search and its measure are ours.
use crate::model::{Node, Part};

/// What is known of a photo to find its place.
#[derive(Clone, Debug)]
pub struct Want {
    pub id: String,
    /// its width for a height of 1
    pub aspect: f32,
    /// how good it is, about 1
    pub score: f32,
    pub color: [f32; 3],
    /// how much of its width and of its height its faces take
    pub faces: (f32, f32),
}

/// A small generator, the same on every device.
pub(crate) struct Dice(u64);
impl Dice {
    pub(crate) fn new(seed: u64) -> Self { Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5851_F42D_4C95_7F2D) }
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub(crate) fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    pub(crate) fn unit(&mut self) -> f32 { (self.next() >> 40) as f32 / (1u64 << 24) as f32 }
    pub(crate) fn mix<T>(&mut self, a: &mut [T]) { for i in (1..a.len()).rev() { a.swap(i, self.below(i + 1)); } }
}

const LEAF: u32 = u32::MAX;
#[derive(Clone, Copy)]
struct N { across: bool, a: u32, b: u32 }
// a leaf has `a` = LEAF and its photo in `b`
struct Tree { nodes: Vec<N>, root: u32 }

// a place's width as its height asks: w = k h + m, gaps and all
#[derive(Clone, Copy, Default)]
struct Line { k: f32, m: f32 }

/// The place of `w` by `h` divided among the photos, with `gap` between them.
/// All of one unit. None for no photo.
pub fn fill(photos: &[Want], w: f32, h: f32, gap: f32, seed: u64) -> Option<Node> {
    let n = photos.len();
    match n { 0 => return None, 1 => return Some(Node::Tile(photos[0].id.clone())), _ => {} }
    let mut dice = Dice::new(seed);
    // places with their half gaps
    let (w, h) = (w + gap, h + gap);
    let mut s = Search { photos, w, h, gap, lines: vec![Line::default(); 2 * n], boxes: vec![(0.0, 0.0, 0.0, 0.0); 2 * n], order: Vec::with_capacity(2 * n), total: photos.iter().map(|p| p.score).sum() };
    let tries = if n < 5 { 6 } else { 4 };
    let steps = (1500 + 500 * n).min(24_000) / tries * 2;
    let mut best: Option<(f32, Tree)> = None;
    for _ in 0..tries {
        let mut t = s.random(&mut dice);
        let mut cost = s.cost(&t);
        let mut kept = (cost, t.nodes.clone());
        for i in 0..steps {
            // at first a worse one is taken now and then, later never
            let heat = 0.6 * (1.0 - i as f32 / steps as f32).powi(2);
            let undo = s.step(&mut t, &mut dice);
            let c = s.cost(&t);
            if c <= cost || (heat > 0.0 && dice.unit() < ((cost - c) / heat.max(1e-6)).exp()) {
                cost = c;
                if c < kept.0 { kept.0 = c; kept.1.clone_from(&t.nodes); }
            } else {
                for (i, n) in undo.into_iter().rev().flatten() { t.nodes[i] = n; }
            }
        }
        if best.as_ref().is_none_or(|b| kept.0 < b.0) { best = Some((kept.0, Tree { nodes: kept.1, root: t.root })); }
    }
    let t = best?.1;
    s.cost(&t);
    Some(s.out(&t, t.root))
}

struct Search<'a> {
    photos: &'a [Want],
    w: f32,
    h: f32,
    gap: f32,
    lines: Vec<Line>,
    boxes: Vec<(f32, f32, f32, f32)>,
    order: Vec<u32>,
    total: f32,
}

type Undo = [Option<(usize, N)>; 2];

impl Search<'_> {
    fn random(&self, dice: &mut Dice) -> Tree {
        let n = self.photos.len();
        let mut ids: Vec<u32> = (0..n as u32).collect();
        dice.mix(&mut ids);
        let mut t = Tree { nodes: Vec::with_capacity(2 * n), root: 0 };
        t.root = self.grow(&mut t.nodes, &ids, self.w / self.h, dice);
        t
    }
    fn grow(&self, nodes: &mut Vec<N>, ids: &[u32], shape: f32, dice: &mut Dice) -> u32 {
        let n = if let [one] = ids { N { across: false, a: LEAF, b: *one } } else {
            let cut = (((0.25 + 0.5 * dice.unit()) * ids.len() as f32) as usize).clamp(1, ids.len() - 1);
            let part = cut as f32 / ids.len() as f32;
            let across = dice.unit() < shape / (shape + 1.0 / shape);
            let (one, two) = if across { (shape * part, shape * (1.0 - part)) } else { (shape / part, shape / (1.0 - part)) };
            let a = self.grow(nodes, &ids[..cut], one, dice);
            let b = self.grow(nodes, &ids[cut..], two, dice);
            N { across, a, b }
        };
        nodes.push(n);
        nodes.len() as u32 - 1
    }

    // one small change, and how to undo it
    fn step(&self, t: &mut Tree, dice: &mut Dice) -> Undo {
        let n = t.nodes.len();
        let pick = |dice: &mut Dice, leaf: bool| loop { let i = dice.below(n); if (t.nodes[i].a == LEAF) == leaf { break i; } };
        match dice.below(10) {
            // two photos change places
            0..=4 => {
                let (i, j) = (pick(dice, true), pick(dice, true));
                let u = [Some((i, t.nodes[i])), Some((j, t.nodes[j]))];
                let b = t.nodes[i].b;
                t.nodes[i].b = t.nodes[j].b;
                t.nodes[j].b = b;
                u
            }
            // a line is turned
            5..=6 => { let i = pick(dice, false); let u = [Some((i, t.nodes[i])), None]; t.nodes[i].across ^= true; u }
            // what is on one side goes to the other
            7 => { let i = pick(dice, false); let u = [Some((i, t.nodes[i])), None]; let m = &mut t.nodes[i]; std::mem::swap(&mut m.a, &mut m.b); u }
            // a part goes one level up or down
            _ => {
                let i = pick(dice, false);
                let was = t.nodes[i];
                // the side that is divided again is `a`
                let n = if t.nodes[was.a as usize].a != LEAF { was } else { N { across: was.across, a: was.b, b: was.a } };
                let j = n.a as usize;
                if t.nodes[j].a == LEAF { return [None, None]; }
                let u = [Some((i, was)), Some((j, t.nodes[j]))];
                t.nodes[i] = n;
                // (x y) z becomes x' (y z): z and x change places
                let (z, x) = (t.nodes[i].b, t.nodes[j].a);
                t.nodes[i].b = x;
                t.nodes[j].a = z;
                if dice.below(2) == 0 { t.nodes[j].across ^= true; }
                u
            }
        }
    }

    // measures every place and gives what is wrong with them all
    fn cost(&mut self, t: &Tree) -> f32 {
        self.order.clear();
        self.order.push(t.root);
        let mut i = 0;
        while i < self.order.len() {
            let n = t.nodes[self.order[i] as usize];
            if n.a != LEAF { self.order.push(n.a); self.order.push(n.b); }
            i += 1;
        }
        for &i in self.order.iter().rev() {
            let n = t.nodes[i as usize];
            self.lines[i as usize] = if n.a == LEAF {
                // the photo and half a gap round it
                let a = self.photos[n.b as usize].aspect;
                Line { k: a, m: self.gap * (1.0 - a) }
            } else {
                let (a, b) = (self.lines[n.a as usize], self.lines[n.b as usize]);
                if n.across { Line { k: a.k + b.k, m: a.m + b.m } } else {
                    // h = (w - m) / k for each, and they add up
                    let k = 1.0 / (1.0 / a.k + 1.0 / b.k);
                    Line { k, m: k * (a.m / a.k + b.m / b.k) }
                }
            };
        }
        self.boxes[t.root as usize] = (0.0, 0.0, self.w, self.h);
        let area = self.w * self.h;
        let usual = (area / self.photos.len() as f32).sqrt();
        let mut cost = 0.0;
        for at in 0..self.order.len() {
            let i = self.order[at] as usize;
            let (x, y, w, h) = self.boxes[i];
            let n = t.nodes[i];
            if n.a != LEAF {
                let s = self.share(n, w, h);
                (self.boxes[n.a as usize], self.boxes[n.b as usize]) = if n.across { ((x, y, w * s, h), (x + w * s, y, w - w * s, h)) } else { ((x, y, w, h * s), (x, y + h * s, w, h - h * s)) };
                continue;
            }
            let p = &self.photos[n.b as usize];
            let (w, h) = (w - self.gap, h - self.gap);
            if w <= 0.001 || h <= 0.001 { cost += 100.0; continue; }
            let c = w / h;
            let (sw, sh) = if c < p.aspect { (c / p.aspect, 1.0) } else { (1.0, p.aspect / c) };
            let lost = 1.0 - sw * sh;
            cost += 7.0 * lost * lost + 1.2 * lost;
            // a face cut is worse than anything else
            let cut = (p.faces.0 - sw).max(0.0) + (p.faces.1 - sh).max(0.0);
            if cut > 0.0 { cost += 15.0 + 40.0 * cut; }
            let size = (w * h * self.total / (area * p.score)).ln();
            cost += 0.3 * size * size;
            // neither a slit nor a stamp
            let thin = w.min(h) / usual;
            if thin < 0.55 { cost += 8.0 * (0.55 - thin) * (0.55 - thin) * 4.0; }
        }
        cost + self.colours(t)
    }

    // those beside each other in the tree, mostly beside each other on the page
    fn colours(&self, t: &Tree) -> f32 {
        let mut sum = 0.0;
        for &i in &self.order {
            let n = t.nodes[i as usize];
            if n.a == LEAF { continue; }
            let (a, b) = (self.last(t, n.a, true), self.last(t, n.b, false));
            let (a, b) = (self.photos[a].color, self.photos[b].color);
            sum += ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        }
        sum * 0.35
    }
    fn last(&self, t: &Tree, mut i: u32, right: bool) -> usize {
        loop { let n = t.nodes[i as usize]; if n.a == LEAF { return n.b as usize; } i = if right { n.b } else { n.a }; }
    }

    // the first part's share, when both are drawn to fill the whole alike
    fn share(&self, n: N, w: f32, h: f32) -> f32 {
        let (a, b) = (self.lines[n.a as usize], self.lines[n.b as usize]);
        let (x, y) = if n.across { (a.k * h + a.m, b.k * h + b.m) } else { ((w - a.m) / a.k, (w - b.m) / b.k) };
        let (x, y) = (x.max(1e-4), y.max(1e-4));
        (x / (x + y)).clamp(0.02, 0.98)
    }

    fn out(&self, t: &Tree, i: u32) -> Node {
        let n = t.nodes[i as usize];
        if n.a == LEAF { return Node::Tile(self.photos[n.b as usize].id.clone()); }
        // lines of one direction are one division, so each can be dragged alone
        let mut parts = Vec::new();
        self.flat(t, i, n.across, &mut parts);
        Node::Split { across: n.across, parts }
    }
    fn flat(&self, t: &Tree, i: u32, across: bool, parts: &mut Vec<Part>) {
        let n = t.nodes[i as usize];
        if n.a != LEAF && n.across == across { self.flat(t, n.a, across, parts); self.flat(t, n.b, across, parts); return; }
        let (_, _, w, h) = self.boxes[i as usize];
        parts.push(Part { share: (if across { w / self.w } else { h / self.h }).max(1e-4), node: self.out(t, i) });
    }
}

/// Photos in their order: in equal places, or a line with each in its shape.
/// None where a line would cut them to slits: they are arranged freely then.
pub(crate) fn line_up(photos: &[Want], form: &str, w: f32, h: f32) -> Option<Node> {
    match photos { [] => return None, [one] => return Some(Node::Tile(one.id.clone())), _ => {} }
    let tile = |p: &Want| Node::Tile(p.id.clone());
    let line = |of: &[Want], across: bool, share: &dyn Fn(&Want) -> f32| if let [one] = of { tile(one) } else { Node::Split { across, parts: of.iter().map(|p| Part { share: share(p), node: tile(p) }).collect() } };
    let long = match form {
        "down" => photos.iter().map(|p| w / p.aspect).sum::<f32>() / h,
        "across" => photos.iter().map(|p| h * p.aspect).sum::<f32>() / w,
        _ => 1.0,
    };
    if photos.len() > 2 && !(0.55..=1.8).contains(&long) { return None; }
    Some(match form {
        "rows" => line(photos, false, &|_| 1.0),
        "columns" => line(photos, true, &|_| 1.0),
        "down" => line(photos, false, &|p| 1.0 / p.aspect.clamp(0.4, 4.0)),
        "across" => line(photos, true, &|p| p.aspect.clamp(0.25, 2.5)),
        _ => {
            // as many rows as keep the places nearest the photos' own shape
            let n = photos.len();
            let usual = (photos.iter().map(|p| p.aspect.ln()).sum::<f32>() / n as f32).exp();
            let wrong = |rows: usize| { let across = n as f32 / rows as f32; ((w / across) / (h / rows as f32) / usual).ln().abs() + if n % rows != 0 { 0.25 } else { 0.0 } };
            let rows = (1..=n).min_by(|a, b| wrong(*a).total_cmp(&wrong(*b))).unwrap_or(1);
            let (least, more) = (n / rows, n % rows);
            let mut parts = Vec::new();
            let mut at = 0;
            for r in 0..rows {
                // the fuller rows last
                let take = least + usize::from(r >= rows - more);
                parts.push(Part { share: 1.0, node: line(&photos[at..at + take], true, &|_| 1.0) });
                at += take;
            }
            if parts.len() == 1 { parts.remove(0).node } else { Node::Split { across: false, parts } }
        }
    })
}
