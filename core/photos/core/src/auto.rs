//! Auto straighten and Auto perspective (photos.md, Crop: the spec): the
//! numbers that the lines seen in a photo agree on, or none where they are too
//! few or disagree. No chance in it: the same lines give the same numbers.
use crate::frame::{correction, Frame, Geometry, Perspective, LENS, LENSES, REACH};
use crate::guides::{kind, off, placed, solve, Found, Guide, Kind, Line, MOST_STRETCH};

/// A line seen in a photo: its ends, in fractions of the photo as taken and
/// upright, and its length, in the photo's longer side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen { pub from: (f64, f64), pub to: (f64, f64), pub length: f64 }

// a line further than this from upright and from level is neither
const LEAN: f64 = 25.0;
// how near to straight a line has to come to count for a correction, in degrees
const AGREES: f64 = 0.8;
// how many of the longest lines are tried in pairs
const TRIED: usize = 40;
// and how many by twos together with the uprights, which takes longer
const TWOS: usize = 12;
// a photo held further off than this was meant to be
const MOST_ANGLE: f64 = 20.0;

fn sorted(seen: &[Seen], size: (f64, f64), flip: bool, turns: u8, of: Kind) -> Vec<Line> {
    let still = correction(&Perspective::default(), 0.0);
    seen.iter().filter(|s| kind(s.from, s.to, size, turns) == of)
        .map(|s| Line { weight: s.length, ..placed(&Guide { kind: of, from: s.from, to: s.to }, size, flip, turns) })
        .filter(|l| l.weight > 0.0 && off(l, &still).abs().to_degrees() <= LEAN).collect()
}

fn weight(lines: &[Line]) -> f64 { lines.iter().map(|l| l.weight).sum() }

fn agreeing(lines: &[Line], m: &[[f64; 3]; 3], within: f64) -> Vec<Line> {
    lines.iter().filter(|l| off(l, m).abs().to_degrees() <= within).copied().collect()
}

// the slider and the angle under which two lines of a kind are both straight,
// by the point they meet at
fn of_two(a: &Line, b: &Line, lens: f64) -> Option<(Perspective, f64)> {
    let through = |l: &Line| (l.a.1 - l.b.1, l.b.0 - l.a.0, l.a.0 * l.b.1 - l.a.1 * l.b.0);
    let (p, q) = (through(a), through(b));
    let (mut x, mut y, mut w) = (p.1 * q.2 - p.2 * q.1, p.2 * q.0 - p.0 * q.2, p.0 * q.1 - p.1 * q.0);
    // from above, or from the left
    let upright = a.kind == Kind::Upright;
    if (if upright { y } else { x }) < 0.0 { (x, y, w) = (-x, -y, -w); }
    let l = if upright { -w / y } else { -w / x };
    let m = lens * lens / ((1.0 + lens * lens * l * l).sqrt() + 1.0);
    let (slider, angle) = if upright { (l / REACH * 100.0, (x / (y * (1.0 + m * l * l))).atan()) } else { (-l / REACH * 100.0, -(y / (x * (1.0 + m * l * l))).atan()) };
    if !slider.is_finite() || !angle.is_finite() || slider.abs() > 100.0 || angle.to_degrees().abs() > MOST_ANGLE { return None; }
    let p = Perspective { lens, ..Default::default() };
    Some((if upright { Perspective { vertical: slider, ..p } } else { Perspective { horizontal: slider, ..p } }, angle.to_degrees()))
}

// the correction most of the lines of one kind agree on, and those lines
fn agreed(lines: &[Line], lens: f64) -> Option<(Found, Vec<Line>)> {
    let first = lines.first()?;
    let tried = &lines[..lines.len().min(TRIED)];
    let none = Perspective { lens, ..Default::default() };
    let still = correction(&none, 0.0);
    let sign = if first.kind == Kind::Upright { 1.0 } else { -1.0 };
    let alone = tried.iter().map(|l| (none, sign * off(l, &still).to_degrees()));
    let pairs = (0..tried.len()).flat_map(|i| (i + 1..tried.len()).map(move |k| (i, k))).filter_map(|(i, k)| of_two(&tried[i], &tried[k], lens));
    let mut best: Option<(f64, Vec<Line>)> = None;
    for (p, angle) in alone.chain(pairs) {
        let with = agreeing(lines, &correction(&p, angle), AGREES);
        let w = weight(&with);
        if best.as_ref().is_none_or(|(b, _)| w > *b + 1e-9) { best = Some((w, with)); }
    }
    let (_, mut with) = best?;
    let moved = [first.kind == Kind::Upright, first.kind == Kind::Level, true, false, false];
    let mut found = solve(&with, moved, lens);
    for within in [AGREES, AGREES / 2.0] {
        let again = agreeing(lines, &correction(&found.perspective, found.straighten), within);
        if again.len() < 2 { break; }
        with = again;
        found = solve(&with, moved, lens);
    }
    Some((found, with))
}

// whether lines that agree are enough to go by: several, long enough together,
// not all in one place, and most of the lines of their kind
fn clear(with: &[Line], all: &[Line]) -> bool {
    let middle = |l: &Line| if l.kind == Kind::Upright { l.a.0 + l.b.0 } else { l.a.1 + l.b.1 };
    let (lo, hi) = with.iter().map(middle).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
    with.len() >= 3 && weight(with) >= 0.4 && hi - lo >= 0.3 && weight(with) >= 0.5 * weight(all)
}

/// The angle that levels a photo `w` by `h`, by tenths of a degree: its
/// uprights', else its horizon's.
pub fn levelled(seen: &[Seen], size: (f64, f64), flip: bool, turns: u8) -> Option<f64> {
    let uprights = sorted(seen, size, flip, turns, Kind::Upright);
    let by_uprights = agreed(&uprights, LENS).filter(|(_, with)| clear(with, &uprights)).map(|(f, _)| f.straighten);
    let levels = sorted(seen, size, flip, turns, Kind::Level);
    // a horizon, or lines that are all level together: one angle, no perspective
    let still = correction(&Perspective::default(), 0.0);
    let angle = |l: &Line| -off(l, &still).to_degrees();
    let near = |a: f64| levels.iter().filter(move |l| (angle(l) - a).abs() <= AGREES).copied().collect::<Vec<_>>();
    let by_levels = levels.iter().take(TRIED).map(|l| near(angle(l))).fold(Vec::new(), |best, v| if weight(&v) > weight(&best) + 1e-9 { v } else { best });
    let longest = by_levels.iter().map(|l| l.weight).fold(0.0, f64::max);
    let by_levels = (weight(&by_levels) >= 0.5 && longest >= 0.2 && weight(&by_levels) >= 0.6 * weight(&levels))
        .then(|| by_levels.iter().map(|l| angle(l) * l.weight).sum::<f64>() / weight(&by_levels));
    let found = match (by_uprights, by_levels) {
        (Some(u), Some(l)) if (u - l).abs() > 2.0 => return None,
        (Some(u), _) => u,
        (None, l) => l?,
    };
    (found.abs() <= MOST_ANGLE).then(|| (found * 10.0).round() / 10.0 + 0.0)
}

/// The perspective and angle that the uprights and the levels ask for, as far
/// as each is clear; none where neither is.
pub fn corrected(seen: &[Seen], size: (f64, f64), flip: bool, turns: u8, lens: Option<f64>) -> Option<Found> {
    let lens = lens.filter(|l| l.is_finite()).unwrap_or(LENS).clamp(LENSES.0, LENSES.1);
    let uprights = sorted(seen, size, flip, turns, Kind::Upright);
    let levels = sorted(seen, size, flip, turns, Kind::Level);
    let drawn = |f: &Found| {
        let g = Geometry { flip, turns, perspective: f.perspective, straighten: f.straighten, crop: None };
        f.straighten.abs() <= MOST_ANGLE && f.perspective.vertical.abs() < 100.0 && f.perspective.horizontal.abs() < 100.0
            && Frame::new(size.0, size.1, &g).stretch() <= MOST_STRETCH
    };
    let up = agreed(&uprights, lens).filter(|(f, with)| clear(with, &uprights) && drawn(f));
    let Some((found, up)) = up else {
        return agreed(&levels, lens).filter(|(f, with)| clear(with, &levels) && drawn(f)).map(|(f, _)| f);
    };
    // with the uprights held, each long level line says how far to the side,
    // by the lens as it is taken to be; else each two of them, by the lens
    // all those lines tell
    let side = |few: &[Line], tried: Vec<Vec<Line>>, free: [bool; 5]| {
        let agree = |f: &Found| agreeing(&levels, &correction(&f.perspective, f.straighten), AGREES);
        let with = |up: &[Line], more: &[Line]| solve(&[up, more].concat(), free, lens);
        let best = tried.iter().map(|l| agree(&with(few, l))).fold(Vec::new(), |best, v| if weight(&v) > weight(&best) + 1e-9 { v } else { best });
        if !clear(&best, &levels) { return None; }
        let whole = with(&up, &best);
        let (again, standing) = (agree(&whole), agreeing(&up, &correction(&whole.perspective, whole.straighten), AGREES));
        if !clear(&again, &levels) || standing.len() != up.len() || !drawn(&whole) { return None; }
        Some(with(&up, &again)).filter(drawn)
    };
    let ones = levels.iter().take(TRIED / 2).map(|l| vec![*l]).collect();
    side(&up, ones, [true, true, true, false, false])
        .or_else(|| {
            let n = levels.len().min(TWOS);
            let twos = (0..n).flat_map(|i| (i + 1..n).map(move |k| (i, k))).map(|(i, k)| vec![levels[i], levels[k]]).collect();
            side(&up[..up.len().min(TWOS / 2)], twos, [true; 5])
        })
        .or(Some(found))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (1600.0, 1200.0);

    // the lines of a wall that an edit would set straight, seen before it
    fn wall(g: &Geometry, uprights: usize, levels: usize) -> Vec<Seen> {
        let f = Frame::new(SIZE.0, SIZE.1, g);
        let seen = |a: (f64, f64), b: (f64, f64)| {
            let (from, to) = (f.to_source(a.0, a.1), f.to_source(b.0, b.1));
            Seen { from, to, length: ((to.0 - from.0) * SIZE.0).hypot((to.1 - from.1) * SIZE.1) / SIZE.0 }
        };
        let at = |i: usize, n: usize| 0.1 + 0.8 * i as f64 / (n.max(2) - 1) as f64;
        let mut out: Vec<Seen> = (0..uprights).map(|i| seen((at(i, uprights), 0.15), (at(i, uprights), 0.8))).collect();
        out.extend((0..levels).map(|i| seen((0.2, at(i, levels)), (0.75, at(i, levels)))));
        out
    }

    #[test]
    fn a_wall_is_set_straight_by_its_lines() {
        for (vertical, horizontal, straighten) in [(0.0, 0.0, 3.3), (35.0, 0.0, -2.0), (-20.0, 30.0, 1.5), (25.0, -25.0, 0.0)] {
            let g = Geometry { perspective: Perspective { vertical, horizontal, ..Default::default() }, straighten, ..Default::default() };
            let f = corrected(&wall(&g, 6, 6), SIZE, false, 0, None).unwrap();
            assert!((f.perspective.vertical - vertical).abs() < 0.1 && (f.perspective.horizontal - horizontal).abs() < 0.1 && (f.straighten - straighten).abs() < 0.05, "{g:?}: {f:?}");
            assert_eq!(f, corrected(&wall(&g, 6, 6), SIZE, false, 0, None).unwrap());
        }
        // a lens that is not the one it is taken for: its lines tell it
        let g = Geometry { perspective: Perspective { vertical: 40.0, horizontal: -25.0, lens: 3.0, ..Default::default() }, straighten: 2.0, ..Default::default() };
        let (lines, f) = (wall(&g, 6, 6), corrected(&wall(&g, 6, 6), SIZE, false, 0, None).unwrap());
        let m = correction(&f.perspective, f.straighten);
        for kind in [Kind::Upright, Kind::Level] { assert!(f.perspective.horizontal < 0.0 && sorted(&lines, SIZE, false, 0, kind).iter().all(|l| off(l, &m).to_degrees().abs() < 0.1), "{f:?}"); }
        // uprights alone; levels alone
        let g = Geometry { perspective: Perspective { vertical: 30.0, ..Default::default() }, straighten: 2.0, ..Default::default() };
        let f = corrected(&wall(&g, 5, 0), SIZE, false, 0, None).unwrap();
        assert!((f.perspective.vertical - 30.0).abs() < 0.1 && f.perspective.horizontal == 0.0);
        assert_eq!(levelled(&wall(&g, 5, 0), SIZE, false, 0), Some(2.0));
        let level = Geometry { straighten: -4.0, ..Default::default() };
        assert_eq!(levelled(&wall(&level, 0, 1), SIZE, false, 0), Some(-4.0), "a horizon is enough");
    }

    #[test]
    fn too_few_lines_or_lines_that_disagree_change_nothing() {
        assert_eq!((levelled(&[], SIZE, false, 0), corrected(&[], SIZE, false, 0, None)), (None, None));
        let tilted = |deg: f64| Geometry { straighten: deg, ..Default::default() };
        assert_eq!(corrected(&wall(&tilted(5.0), 2, 0), SIZE, false, 0, None), None, "two lines");
        // half one way, half the other
        let mixed = [wall(&tilted(6.0), 0, 2), wall(&tilted(-6.0), 0, 2), wall(&tilted(1.0), 0, 2)].concat();
        assert_eq!(levelled(&mixed, SIZE, false, 0), None);
        // the uprights say one thing and the horizon another
        let apart = [wall(&tilted(6.0), 4, 0), wall(&tilted(-3.0), 0, 2)].concat();
        assert_eq!(levelled(&apart, SIZE, false, 0), None);
    }
}
