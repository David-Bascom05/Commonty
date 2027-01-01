//! Finding without a model: the photo cut into patches of one colour, joined
//! step by step into a tree of larger ones. It finds things that stand out in
//! colour; it knows nothing of what they are, so the ready ones and words need
//! a model. The patches are Felzenszwalb and Huttenlocher's (2004) and the
//! joining is Ward's, both written here from the papers.
use crate::{Ask, Finder, Found, Mask, Picture, Reading, Why};
use std::collections::BTreeMap;

pub struct Plain;

// the longest side it looks at, and how many patches it joins from
const SIDE: u32 = 320;
const PATCHES: usize = 400;

// a patch, or two joined
struct Node {
    colour: [f64; 3],
    n: f64,
    up: Option<usize>,
    kids: Option<(usize, usize)>,
    // what joining its two cost: how unlike they were
    cost: f64,
}

struct Read {
    w: u32,
    h: u32,
    // the small picture's size, and the patch each of its pixels is in
    small: (usize, usize),
    patch: Vec<usize>,
    nodes: Vec<Node>,
    patches: usize,
}

fn root(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i { up[i] = up[up[i]]; i = up[i]; }
    i
}

impl Finder for Plain {
    fn read(&self, p: &Picture) -> Result<Box<dyn Reading>, Why> {
        let by = f64::from(p.w.max(p.h)) / f64::from(SIDE.min(p.w.max(p.h)));
        let (w, h) = (((f64::from(p.w) / by) as usize).max(1), ((f64::from(p.h) / by) as usize).max(1));
        // averaged down, then as the eye has it
        let mut px = vec![[0f64; 3]; w * h];
        for (y, row) in px.chunks_exact_mut(w).enumerate() {
            for (x, out) in row.iter_mut().enumerate() {
                let span = |i: usize, n: usize, full: u32| (i * full as usize / n, ((i + 1) * full as usize / n).max(i * full as usize / n + 1));
                let ((x0, x1), (y0, y1)) = (span(x, w, p.w), span(y, h, p.h));
                for yy in y0..y1 { for c in &p.rgb[yy * p.w as usize + x0..yy * p.w as usize + x1] { for k in 0..3 { out[k] += f64::from(c[k]); } } }
                let n = ((x1 - x0) * (y1 - y0)) as f64;
                let [r, g, b] = out.map(|v| (v / n).clamp(0.0, 1.0).cbrt());
                // light and two colours, light counting less: shade is not a thing
                *out = [(r + g + b) / 3.0 * 0.7, r - g, (r + g) / 2.0 - b];
            }
        }
        let unlike = |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>();
        let mut edges = Vec::with_capacity(w * h * 2);
        for y in 0..h { for x in 0..w {
            let i = y * w + x;
            if x + 1 < w { edges.push((unlike(&px[i], &px[i + 1]).sqrt(), i, i + 1)); }
            if y + 1 < h { edges.push((unlike(&px[i], &px[i + w]).sqrt(), i, i + w)); }
        } }
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut up, mut n, mut most): (Vec<usize>, _, _) = ((0..w * h).collect(), vec![1usize; w * h], vec![0f64; w * h]);
        const LOOSE: f64 = 0.6;
        for &(d, a, b) in &edges {
            let (a, b) = (root(&mut up, a), root(&mut up, b));
            if a != b && d <= (most[a] + LOOSE / n[a] as f64).min(most[b] + LOOSE / n[b] as f64) {
                up[b] = a; n[a] += n[b]; most[a] = d;
            }
        }
        // the small ones into a neighbour, until few enough are left to join
        let mut least = (w * h / 4000).max(2);
        loop {
            for &(_, a, b) in &edges {
                let (a, b) = (root(&mut up, a), root(&mut up, b));
                if a != b && n[a].min(n[b]) < least { up[b] = a; n[a] += n[b]; }
            }
            if (0..w * h).filter(|&i| up[i] == i).count() <= PATCHES { break; }
            least *= 2;
        }
        let mut names = BTreeMap::new();
        let mut nodes: Vec<Node> = Vec::new();
        let patch: Vec<usize> = (0..w * h).map(|i| {
            let r = root(&mut up, i);
            let id = *names.entry(r).or_insert_with(|| { nodes.push(Node { colour: [0.0; 3], n: 0.0, up: None, kids: None, cost: 0.0 }); nodes.len() - 1 });
            let node = &mut nodes[id];
            for (c, v) in node.colour.iter_mut().zip(px[i]) { *c += v; }
            node.n += 1.0;
            id
        }).collect();
        for n in &mut nodes { n.colour = n.colour.map(|c| c / n.n); }
        let patches = nodes.len();
        // which touch, and then the two least unlike joined, again and again
        let mut beside: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); patches];
        for &(_, a, b) in &edges { let (a, b) = (patch[a], patch[b]); if a != b { beside[a].insert(b); beside[b].insert(a); } }
        let cost = |a: &Node, b: &Node| a.n * b.n / (a.n + b.n) * unlike(&a.colour, &b.colour);
        loop {
            let mut best: Option<(f64, usize, usize)> = None;
            for a in 0..nodes.len() {
                if nodes[a].up.is_some() { continue; }
                for &b in beside[a].range(a + 1..) {
                    let c = cost(&nodes[a], &nodes[b]);
                    if best.is_none_or(|(d, ..)| c < d) { best = Some((c, a, b)); }
                }
            }
            let Some((c, a, b)) = best else { break };
            let id = nodes.len();
            let n = nodes[a].n + nodes[b].n;
            let colour = std::array::from_fn(|k| (nodes[a].colour[k] * nodes[a].n + nodes[b].colour[k] * nodes[b].n) / n);
            let c = c.max(nodes[a].cost).max(nodes[b].cost);
            nodes.push(Node { colour, n, up: None, kids: Some((a, b)), cost: c });
            (nodes[a].up, nodes[b].up) = (Some(id), Some(id));
            let near: std::collections::BTreeSet<usize> = beside[a].union(&beside[b]).copied().filter(|&x| x != a && x != b).collect();
            for &x in &near { beside[x].remove(&a); beside[x].remove(&b); beside[x].insert(id); }
            (beside[a], beside[b]) = Default::default();
            beside.push(near);
        }
        Ok(Box::new(Read { w: p.w, h: p.h, small: (w, h), patch, nodes, patches }))
    }
}

impl Read {
    // the patches under a node
    fn under(&self, node: usize, out: &mut [bool]) {
        let mut todo = vec![node];
        while let Some(i) = todo.pop() {
            match self.nodes[i].kids { Some((a, b)) => todo.extend([a, b]), None => out[i] = true }
        }
    }

    // as large as the photo that was read, smooth between the small pixels
    fn mask(&self, of: &[bool]) -> Result<Mask, Why> {
        let (w, h) = self.small;
        let small = Mask::new(w as u32, h as u32, self.patch.iter().map(|&p| if of[p] { 255 } else { 0 }).collect())?;
        if (self.w, self.h) == (w as u32, h as u32) { return Ok(small); }
        let mut cover = vec![0u8; self.w as usize * self.h as usize];
        // only round what is there: the rest stays 0
        if let Some((x, y, bw, bh)) = small.bounds() {
            let (fw, fh) = (self.w as f32, self.h as f32);
            let span = |from: u32, n: u32, small: usize, full: u32| {
                let to = |v: u32| (u64::from(v) * u64::from(full) / small as u64) as usize;
                to(from.saturating_sub(1))..to((from + n + 1).min(small as u32))
            };
            let across = span(x, bw, w, self.w);
            for y in span(y, bh, h, self.h) {
                for x in across.clone() {
                    let v = small.at((x as f32 + 0.5) / fw, (y as f32 + 0.5) / fh);
                    cover[y * self.w as usize + x] = ((v - 0.25).clamp(0.0, 0.5) * 510.0) as u8;
                }
            }
        }
        Mask::new(self.w, self.h, cover)
    }

    fn found(&self, of: &[bool]) -> Result<Found, Why> { Ok(Found { name: String::new(), sure: 0.5, mask: self.mask(of)? }) }
}

impl Reading for Read {
    fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why> {
        ask.check()?;
        let (w, h) = self.small;
        let all = (w * h) as f64;
        match ask {
            Ask::Point(p) => {
                let at = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
                // up the tree from the patch there: a step that costs far more
                // than the last ends a thing
                let mut ends: Vec<(f64, usize)> = Vec::new();
                let mut i = self.patch[at(p.y, h) * w + at(p.x, w)];
                while let Some(up) = self.nodes[i].up {
                    let least = all * 1e-5;
                    if self.nodes[i].n < all * 0.6 { ends.push(((self.nodes[up].cost + least) / (self.nodes[i].cost + least), i)); }
                    i = up;
                }
                // the largest that ends clearly, else the one that ends most
                const CLEAR: f64 = 2.0;
                let Some(&(_, whole)) = ends.iter().rfind(|e| e.0 > CLEAR).or(ends.iter().max_by(|a, b| a.0.total_cmp(&b.0))) else { return Ok(vec![]) };
                ends.retain(|&(d, i)| i != whole && d > CLEAR && self.nodes[i].n < self.nodes[whole].n * 0.8);
                ends.sort_by(|a, b| self.nodes[b.1].n.total_cmp(&self.nodes[a.1].n));
                ends.truncate(2);
                std::iter::once(whole).chain(ends.into_iter().map(|(_, i)| i)).map(|i| {
                    let mut of = vec![false; self.patches];
                    self.under(i, &mut of);
                    self.found(&of)
                }).collect()
            }
            Ask::Circle(line) => {
                let inside = Mask::outline(w as u32, h as u32, line)?;
                let mut part = vec![0f64; self.patches];
                for (&p, &v) in self.patch.iter().zip(inside.cover()) { part[p] += f64::from(v) / 255.0; }
                let of: Vec<bool> = (0..self.patches).map(|p| part[p] > self.nodes[p].n * 0.9).collect();
                if of.contains(&true) { Ok(vec![self.found(&of)?]) } else { Ok(vec![]) }
            }
            Ask::Box(r) => {
                // the largest joined patches that lie wholly in it
                let mut out = vec![true; self.patches];
                for (i, &p) in self.patch.iter().enumerate() {
                    let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                    if x < r.x * w as f32 || y < r.y * h as f32 || x > (r.x + r.w) * w as f32 || y > (r.y + r.h) * h as f32 { out[p] = false; }
                }
                let mut whole = out.clone();
                for n in &self.nodes[self.patches..] { let v = n.kids.is_some_and(|(a, b)| whole[a] && whole[b]); whole.push(v); }
                (0..self.nodes.len()).filter(|&i| whole[i] && self.nodes[i].up.is_none_or(|u| !whole[u])).map(|i| {
                    let mut of = vec![false; self.patches];
                    self.under(i, &mut of);
                    self.found(&of)
                }).collect()
            }
            Ask::Ready(_) | Ask::Words(_) => Err(Why::NeedsModel),
            Ask::Outline(_) | Ask::Brush { .. } => Err(Why::Bad("selection")),
        }
    }
}
