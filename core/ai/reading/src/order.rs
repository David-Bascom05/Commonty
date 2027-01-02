//! The order a person reads the lines in: lines under each other and as long as each other are a block, and a block is read
//! to its end before the next
use crate::find::Box;

/// A line's numbers along the page's own direction: from, to, its middle's height, half its height
struct Lies {
    from: f32,
    to: f32,
    y: f32,
    half: f32,
}

/// The boxes' numbers in the order they are read
pub fn order(boxes: &[Box]) -> Vec<usize> {
    let Some((a, b)) = along(boxes) else { return Vec::new() };
    let lies: Vec<Lies> = boxes
        .iter()
        .map(|x| {
            let (m, h) = (x.middle[0] * a + x.middle[1] * b, x.half);
            // a line across the page's direction takes up its height there
            let same = (x.along[0] * a + x.along[1] * b).abs();
            let reach = h[0] * same + h[1] * (1.0 - same);
            Lies { from: m - reach, to: m + reach, y: x.middle[1] * a - x.middle[0] * b, half: h[1] * same + h[0] * (1.0 - same) }
        })
        .collect();
    let mut down: Vec<usize> = (0..boxes.len()).collect();
    down.sort_by(|i, j| lies[*i].y.total_cmp(&lies[*j].y).then(i.cmp(j)));
    // each line joins the block whose last line it stands under, or begins one
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    for i in down {
        let l = &lies[i];
        let under = |k: &Lies| {
            let both = l.to.min(k.to) - l.from.max(k.from);
            let gap = l.y - l.half - (k.y + k.half);
            both > 0.5 * (l.to - l.from).min(k.to - k.from) && gap < 1.5 * k.half.min(l.half) * 2.0 && gap > -k.half.min(l.half) && l.half.max(k.half) < 1.8 * l.half.min(k.half)
        };
        let found: Vec<usize> = (0..blocks.len()).filter(|b| blocks[*b].last().is_some_and(|k| under(&lies[*k]))).collect();
        match found[..] {
            // under one only: under two it is a line over both columns' width, and begins anew
            [b] => blocks[b].push(i),
            _ => blocks.push(vec![i]),
        }
    }
    // blocks by rows: those beginning at the same height from left to right, unless one ends above the other
    let top = |b: &Vec<usize>| lies[b[0]].y - lies[b[0]].half;
    let mut out = Vec::new();
    blocks.sort_by(|p, q| top(p).total_cmp(&top(q)));
    while !blocks.is_empty() {
        let first = top(&blocks[0]) + lies[blocks[0][0]].half;
        let next = (0..blocks.len()).filter(|b| top(&blocks[*b]) <= first).min_by(|p, q| lies[blocks[*p][0]].from.total_cmp(&lies[blocks[*q][0]].from)).unwrap_or(0);
        out.extend(blocks.remove(next));
    }
    out
}

/// The direction most of the text runs in, longer lines counting for more
fn along(boxes: &[Box]) -> Option<(f32, f32)> {
    let longest = boxes.iter().max_by(|a, b| a.half[0].total_cmp(&b.half[0]))?;
    let (mut x, mut y) = (0.0, 0.0);
    for b in boxes {
        // only those that run about as the longest does
        if b.along[0] * longest.along[0] + b.along[1] * longest.along[1] > 0.9 {
            (x, y) = (x + b.along[0] * b.half[0], y + b.along[1] * b.half[0]);
        }
    }
    let n = f32::hypot(x, y);
    Some(if n > 0.0 { (x / n, y / n) } else { (1.0, 0.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x0: f32, x1: f32, y: f32) -> Box {
        Box { middle: [(x0 + x1) / 2.0, y], along: [1.0, 0.0], half: [(x1 - x0) / 2.0, 8.0] }
    }

    #[test]
    fn two_columns_are_read_one_after_the_other_under_their_heading() {
        // heading, left column of three, right column of three, a line under both; given in no order
        let b = [at(300.0, 500.0, 90.0), at(20.0, 220.0, 50.0), at(20.0, 500.0, 10.0), at(20.0, 220.0, 70.0), at(300.0, 500.0, 50.0), at(20.0, 200.0, 90.0), at(300.0, 480.0, 70.0), at(20.0, 500.0, 160.0)];
        assert_eq!(order(&b), [2, 1, 3, 5, 4, 6, 0, 7]);
    }

    #[test]
    fn a_page_that_is_turned_is_read_as_if_it_were_not() {
        let straight = [at(0.0, 200.0, 0.0), at(0.0, 180.0, 22.0), at(0.0, 190.0, 44.0)];
        for degrees in [20.0f32, 90.0, -75.0] {
            let (s, c) = degrees.to_radians().sin_cos();
            let turned: Vec<Box> = straight.iter().rev().map(|b| Box { middle: [b.middle[0] * c - b.middle[1] * s, b.middle[0] * s + b.middle[1] * c], along: [c, s], half: b.half }).collect();
            assert_eq!(order(&turned), [2, 1, 0], "{degrees}");
        }
        assert!(order(&[]).is_empty());
    }
}
