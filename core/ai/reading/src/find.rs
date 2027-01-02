//! Where the lines are: the first network says of each point how likely it is a line's middle part, and a line is a patch of
//! such points, made wider again. After DB ("Real-time Scene Text Detection with Differentiable Binarization"), with the
//! numbers PP-OCRv6 is published with.

/// A point that may be a line's
const LIKELY: f32 = 0.2;
/// The mean over a whole box
const SURE: f32 = 0.45;
/// How much wider: this much of the patch's area over its edge
const WIDER: f32 = 1.4;
/// The most patches looked at
const MOST: usize = 3000;

/// A box that may be turned: its middle, the way it runs, half its length and half its height, in points
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box {
    pub middle: [f32; 2],
    /// length one; to the right, or up or down for a line on its side
    pub along: [f32; 2],
    pub half: [f32; 2],
}

impl Box {
    /// Above its beginning, above its end, below that, and below its beginning
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let ([x, y], [a, b], [l, h]) = (self.middle, self.along, self.half);
        [(-l, -h), (l, -h), (l, h), (-l, h)].map(|(l, h)| [x + a * l - b * h, y + b * l + a * h])
    }
}

impl Box {
    /// From left to right rather than up or down
    pub fn across(&self) -> bool {
        self.along[0].abs() > 0.7
    }

    /// A line of some letters, not a letter or a mark
    pub fn long(&self) -> bool {
        self.half[0] > 2.5 * self.half[1]
    }

    pub fn holds(&self, p: [f32; 2]) -> bool {
        let (x, y) = (p[0] - self.middle[0], p[1] - self.middle[1]);
        let [a, b] = self.along;
        (x * a + y * b).abs() < self.half[0] && (y * a - x * b).abs() < self.half[1]
    }
}

/// The hull of `points`, sorted, around once
fn hull(points: &mut Vec<[i32; 2]>) -> Vec<[i32; 2]> {
    points.sort_unstable();
    points.dedup();
    let turn = |a: [i32; 2], b: [i32; 2], c: [i32; 2]| i64::from(b[0] - a[0]) * i64::from(c[1] - a[1]) - i64::from(b[1] - a[1]) * i64::from(c[0] - a[0]);
    let half = |points: &mut dyn Iterator<Item = [i32; 2]>| {
        let mut out: Vec<[i32; 2]> = Vec::new();
        for p in points {
            while out.len() > 1 && turn(out[out.len() - 2], out[out.len() - 1], p) <= 0 {
                out.pop();
            }
            out.push(p);
        }
        out
    };
    let (mut a, b) = (half(&mut points.iter().copied()), half(&mut points.iter().rev().copied()));
    if a.len() < 2 {
        return a;
    }
    a.pop();
    a.extend(&b[..b.len() - 1]);
    a
}

/// The smallest box around a hull, its `along` the longer side
fn around(hull: &[[i32; 2]]) -> Box {
    let mut best: Option<(f32, Box)> = None;
    for (i, p) in hull.iter().enumerate() {
        let q = hull[(i + 1) % hull.len()];
        let (dx, dy) = ((q[0] - p[0]) as f32, (q[1] - p[1]) as f32);
        let length = dx.hypot(dy);
        let [a, b] = if length > 0.0 { [dx / length, dy / length] } else { [1.0, 0.0] };
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for r in hull {
            let (x, y) = (r[0] as f32, r[1] as f32);
            for (i, v) in [x * a + y * b, y * a - x * b].into_iter().enumerate() {
                low[i] = low[i].min(v);
                high[i] = high[i].max(v);
            }
        }
        // a point is as wide as a point
        let half = [0, 1].map(|i| (high[i] - low[i] + 1.0) / 2.0);
        let (l, h) = ((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0);
        let found = Box { middle: [l * a - h * b + 0.5, l * b + h * a + 0.5], along: [a, b], half };
        if best.is_none_or(|(area, _)| half[0] * half[1] < area) {
            best = Some((half[0] * half[1], found));
        }
    }
    best.map_or(Box { middle: [0.0; 2], along: [1.0, 0.0], half: [0.0; 2] }, |(_, b)| b)
}

/// Turned so that it runs as text does: along its longer side, to the right; one clearly higher than wide, downwards
fn as_text(mut b: Box) -> Box {
    let [a, c] = b.along;
    // which of its two sides is the one that lies flatter
    if c.abs() > a.abs() {
        b.along = [-c, a];
        b.half.swap(0, 1);
    }
    if b.along[0] < 0.0 {
        b.along = b.along.map(|v| -v);
    }
    // higher than wide: on its side, or written downwards
    if b.half[1] >= b.half[0] * 1.5 {
        b.along = [-b.along[1], b.along[0]];
        b.half.swap(0, 1);
    }
    b
}

/// The mean of `map` over a box
fn mean(map: &[f32], width: usize, height: usize, b: &Box) -> f32 {
    let c = b.corners();
    let reach = |i: usize, most: usize| {
        let (low, high) = c.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[i]), h.max(p[i])));
        (low.max(0.0) as usize, (high.ceil().max(0.0) as usize).min(most))
    };
    let ((x0, x1), (y0, y1)) = (reach(0, width), reach(1, height));
    let (mut sum, mut n) = (0.0f64, 0u32);
    for y in y0..y1 {
        for x in x0..x1 {
            let (dx, dy) = (x as f32 + 0.5 - b.middle[0], y as f32 + 0.5 - b.middle[1]);
            if (dx * b.along[0] + dy * b.along[1]).abs() <= b.half[0] && (dy * b.along[0] - dx * b.along[1]).abs() <= b.half[1] {
                sum += f64::from(map[y * width + x]);
                n += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { (sum / f64::from(n)) as f32 }
}

/// The lines' boxes in `map`, as the network gives it: how likely each point is, row after row
pub fn boxes(map: &[f32], width: usize, height: usize) -> Vec<Box> {
    let mut seen = vec![false; map.len()];
    let (mut out, mut patches) = (Vec::new(), 0);
    let mut stack = Vec::new();
    for start in 0..map.len().min(width * height) {
        if seen[start] || map[start] <= LIKELY {
            continue;
        }
        patches += 1;
        if patches > MOST {
            break;
        }
        // the patch's first and last point of each row are enough for its hull
        let mut rows: std::collections::BTreeMap<i32, (i32, i32)> = std::collections::BTreeMap::new();
        seen[start] = true;
        stack.push(start);
        while let Some(at) = stack.pop() {
            let (x, y) = (at % width, at / width);
            let r = rows.entry(y as i32).or_insert((x as i32, x as i32));
            *r = (r.0.min(x as i32), r.1.max(x as i32));
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let n = ny * width + nx;
                    if !seen[n] && map[n] > LIKELY {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        let mut edge = rows.iter().flat_map(|(y, (a, b))| [[*a, *y], [*b, *y]]).collect();
        let mut b = around(&hull(&mut edge));
        if b.half[0].min(b.half[1]) < 1.5 || mean(map, width, height, &b) < SURE {
            continue;
        }
        let more = b.half[0] * b.half[1] * WIDER / (b.half[0] + b.half[1]);
        b.half = b.half.map(|h| h + more);
        out.push(as_text(b));
    }
    out
}

/// Whether `b` is some of `of` run together: lines of them lie in it one above another
fn several(b: &Box, of: &[Box]) -> bool {
    let down = |o: &Box| (o.middle[1] - b.middle[1]) * b.along[0] - (o.middle[0] - b.middle[0]) * b.along[1];
    let within = || of.iter().filter(|o| o.half[1] < 0.7 * b.half[1] && b.holds(o.middle));
    within().any(|o| within().any(|p| down(p) - down(o) > o.half[1].max(p.half[1])))
}

/// The lines of two looks at one picture: of lines that one saw as one and the other apart those apart, else the first's, and
/// what only the second saw
pub fn both(first: Vec<Box>, second: Vec<Box>) -> Vec<Box> {
    let apart = |a: &[Box], b: &[Box]| a.iter().filter(|x| !several(x, b)).copied().collect::<Vec<_>>();
    let (mut out, more) = (apart(&first, &second), apart(&second, &first));
    let kept = out.len();
    for b in more {
        if !out[..kept].iter().any(|o| o.holds(b.middle) || b.holds(o.middle)) {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map with one box filled in
    fn drawn(width: usize, height: usize, b: &Box) -> Vec<f32> {
        (0..width * height)
            .map(|i| {
                let (dx, dy) = ((i % width) as f32 + 0.5 - b.middle[0], (i / width) as f32 + 0.5 - b.middle[1]);
                let inside = (dx * b.along[0] + dy * b.along[1]).abs() <= b.half[0] && (dy * b.along[0] - dx * b.along[1]).abs() <= b.half[1];
                if inside { 0.9 } else { 0.01 }
            })
            .collect()
    }

    #[test]
    fn a_line_is_found_where_it_is_however_it_is_turned() {
        for degrees in [0.0f32, 12.0, -30.0, 44.0, 90.0, 80.0] {
            let (b, a) = degrees.to_radians().sin_cos();
            let given = Box { middle: [150.0, 140.0], along: [a, b], half: [80.0, 9.0] };
            let found = boxes(&drawn(300, 280, &given), 300, 280);
            assert_eq!(found.len(), 1, "{degrees}");
            let f = found[0];
            assert!((f.middle[0] - 150.0).abs() < 1.5 && (f.middle[1] - 140.0).abs() < 1.5, "{degrees}: {f:?}");
            // wider by 80 * 9 * 1.4 / 89
            assert!((f.half[0] - 91.3).abs() < 2.5 && (f.half[1] - 20.3).abs() < 2.0, "{degrees}: {f:?}");
            assert!((f.along[0] * a + f.along[1] * b).abs() > 0.995, "{degrees}: {f:?}");
        }
    }

    #[test]
    fn two_lines_stay_two_and_faint_or_tiny_patches_are_none() {
        let line = |y| Box { middle: [100.0, y], along: [1.0, 0.0], half: [70.0, 6.0] };
        let mut map = drawn(200, 100, &line(25.0));
        map.iter_mut().zip(drawn(200, 100, &line(60.0))).for_each(|(a, b)| *a = a.max(b));
        assert_eq!(boxes(&map, 200, 100).len(), 2);
        let faint: Vec<f32> = map.iter().map(|v| v * 0.4).collect();
        assert_eq!(boxes(&faint, 200, 100).len(), 0);
        let mut dot = vec![0.0; 200 * 100];
        dot[5050] = 0.9;
        assert_eq!(boxes(&dot, 200, 100).len(), 0);
        assert!(boxes(&[], 0, 0).is_empty());
    }

    #[test]
    fn two_looks_give_each_line_once_and_lines_run_together_apart() {
        let b = |x: f32, y: f32, l: f32, h: f32| Box { middle: [x, y], along: [1.0, 0.0], half: [l, h] };
        let (one, two, price) = (b(50.0, 10.0, 40.0, 5.0), b(50.0, 22.0, 40.0, 5.0), b(200.0, 10.0, 20.0, 5.0));
        let (together, small) = (b(50.0, 16.0, 42.0, 12.0), b(300.0, 90.0, 9.0, 2.0));
        // whichever look ran them together
        assert_eq!(both(vec![together, price], vec![one, two, price, small]), [price, one, two, small]);
        assert_eq!(both(vec![one, two, price], vec![together, price]), [one, two, price]);
        // a line one look saw in words is one line
        let words = [b(25.0, 10.0, 12.0, 4.0), b(75.0, 10.5, 12.0, 4.0)];
        assert_eq!(both(vec![one], words.to_vec()), [one]);
    }
}
