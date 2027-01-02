//! Guide lines (photos.md, Crop: the spec): lines drawn along what should be
//! upright or level, and the perspective and angle that make them so. The
//! numbers are kept in the edit beside the lines, and the picture is drawn from
//! the numbers alone.
use crate::frame::{apply, correction, Frame, Geometry, Perspective, LENS, LENSES, MOST_SKEW};
use serde::{Deserialize, Serialize};

/// The most lines, and the most of one kind.
pub const MOST: usize = 4;
const MOST_OF_A_KIND: usize = 2;
/// The most any part of the photo may be stretched by them.
pub const MOST_STRETCH: f64 = 4.0;
// a line is at least this long, in the photo's longer side
const SHORTEST: f64 = 0.02;
// how far off a line may still be when all is done: a hundredth of a degree
const HELD: f64 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Upright, Level }

impl Kind {
    pub fn other(self) -> Self { if self == Kind::Upright { Kind::Level } else { Kind::Upright } }
}

/// From and to are fractions of the photo as taken and upright; the kind is as
/// the photo is turned.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub kind: Kind,
    pub from: (f64, f64),
    pub to: (f64, f64),
}

/// Why lines are not taken, in the words a person and a program are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused { Count, Place, Short, Apart, Stretch }

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Count => "Draw one to four lines, at most two upright and two level.",
            Refused::Place => "A line has to start and end on the photo.",
            Refused::Short => "That line is too short.",
            Refused::Apart => "These lines can't all be made straight.",
            Refused::Stretch => "These lines would stretch the photo too much.",
        })
    }
}

/// What lines make of a photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub perspective: Perspective,
    pub straighten: f64,
}

/// A line in the turned photo about its middle, in halves of its longer side:
/// where the sums are made.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line { pub kind: Kind, pub a: (f64, f64), pub b: (f64, f64), pub weight: f64 }

/// The kind a line is nearer to, in a photo `w` by `h` turned by `turns`.
pub fn kind(from: (f64, f64), to: (f64, f64), (w, h): (f64, f64), turns: u8) -> Kind {
    let (x, y) = ((to.0 - from.0).abs() * w, (to.1 - from.1).abs() * h);
    if (y >= x) == (turns % 2 == 0) { Kind::Upright } else { Kind::Level }
}

/// The lines as the sums take them, in the photo as `flip` and `turns` leave it.
pub(crate) fn placed(g: &Guide, (w, h): (f64, f64), flip: bool, turns: u8) -> Line {
    let half = w.max(h) / 2.0;
    let at = |(x, y): (f64, f64)| {
        let (mut x, mut y) = ((if flip { 0.5 - x } else { x - 0.5 }) * w / half, (y - 0.5) * h / half);
        for _ in 0..turns % 4 { (x, y) = (-y, x); }
        (x, y)
    };
    Line { kind: g.kind, a: at(g.from), b: at(g.to), weight: 1.0 }
}

/// How far a line is from its kind under a correction, in radians.
pub(crate) fn off(l: &Line, m: &[[f64; 3]; 3]) -> f64 {
    let (a, b) = (apply(m, l.a.0, l.a.1), apply(m, l.b.0, l.b.1));
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    match l.kind {
        Kind::Upright => (x * y.signum()).atan2(y.abs()),
        Kind::Level => (y * x.signum()).atan2(x.abs()),
    }
}

// what is looked for: up-down, left-right, the angle, the skew, the lens
type X = [f64; 5];
// how readily each is moved where the lines leave a choice: a turn of the
// camera before a longer lens, and that before a skew no camera makes
const READY: X = [1.0, 1.0, 1.0, 0.1, 0.5];

fn numbers(x: &X, lens: f64) -> (Perspective, f64) {
    let p = Perspective {
        vertical: (x[0] * 100.0).clamp(-100.0, 100.0),
        horizontal: (x[1] * 100.0).clamp(-100.0, 100.0),
        skew: x[3].clamp(-MOST_SKEW, MOST_SKEW),
        lens: (lens * x[4].exp()).clamp(LENSES.0, LENSES.1),
    };
    (p, x[2].to_degrees().clamp(-45.0, 45.0))
}

/// The numbers under which the lines are off the least, by their weights and
/// with no more moved than it takes. `moved` says which may be.
pub(crate) fn solve(lines: &[Line], moved: [bool; 5], lens: f64) -> Found {
    let offs = |x: &X| -> Vec<f64> {
        let (p, s) = numbers(x, lens);
        let m = correction(&p, s);
        lines.iter().map(|l| off(l, &m) * l.weight.sqrt()).collect()
    };
    let sum = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    let mut x: X = [0.0; 5];
    let mut now = offs(&x);
    let mut least = 1e-9;
    for _ in 0..60 {
        if sum(&now) < 1e-24 { break; }
        // the slopes, then the step that takes them to nothing (Levenberg-Marquardt)
        let slopes: Vec<Vec<f64>> = (0..5).map(|i| {
            if !moved[i] { return vec![0.0; lines.len()]; }
            let step = 1e-5;
            let (mut a, mut b) = (x, x);
            a[i] -= step * READY[i];
            b[i] += step * READY[i];
            offs(&b).iter().zip(offs(&a)).map(|(b, a)| (b - a) / (2.0 * step)).collect()
        }).collect();
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let mut better = false;
        while least < 1e3 {
            let mut m = [[0.0; 6]; 5];
            for (i, row) in m.iter_mut().enumerate() {
                for (k, v) in row[..5].iter_mut().enumerate() { *v = dot(&slopes[i], &slopes[k]) + if i == k { least } else { 0.0 }; }
                row[5] = -dot(&slopes[i], &now);
            }
            let by = eliminated(m);
            let mut next = x;
            for i in 0..5 { next[i] += (by[i] * READY[i]).clamp(-0.5, 0.5); }
            // held to the limits, so that it can come back from them
            let most = [1.0, 1.0, 45f64.to_radians(), MOST_SKEW, 3.0];
            for i in 0..5 { next[i] = next[i].clamp(-most[i], most[i]); }
            let then = offs(&next);
            if sum(&then) < sum(&now) {
                better = sum(&now) - sum(&then) > 1e-14 * sum(&now);
                (x, now) = (next, then);
                least = (least / 10.0).max(1e-9);
                break;
            }
            least *= 10.0;
        }
        if !better { break; }
    }
    let (p, s) = numbers(&x, lens);
    // as they are kept: far finer than can be seen
    let round = |v: f64, to: f64| (v * to).round() / to + 0.0;
    Found { perspective: Perspective { vertical: round(p.vertical, 1e4), horizontal: round(p.horizontal, 1e4), skew: round(p.skew, 1e6), lens: round(p.lens, 1e4) }, straighten: round(s, 1e4) }
}

// five sums with five unknowns
fn eliminated(mut m: [[f64; 6]; 5]) -> X {
    for i in 0..5 {
        let p = (i..5).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs())).unwrap_or(i);
        m.swap(i, p);
        let row = m[i];
        if row[i].abs() < 1e-300 { continue; }
        for (k, r) in m.iter_mut().enumerate() {
            if k == i { continue; }
            let by = r[i] / row[i];
            for (v, of) in r.iter_mut().zip(row) { *v -= by * of; }
        }
    }
    std::array::from_fn(|i| if m[i][i].abs() < 1e-300 { 0.0 } else { m[i][5] / m[i][i] })
}

/// The perspective and angle that make every line what it should be, in a
/// photo `w` by `h` upright that `flip` and `turns` leave; or why not. One line
/// alone sets the angle. `lens` is the photo's own where its file tells it.
pub fn follow(guides: &[Guide], size: (f64, f64), flip: bool, turns: u8, lens: Option<f64>) -> Result<Found, Refused> {
    let of = |k: Kind| guides.iter().filter(|g| g.kind == k).count();
    let (upright, level) = (of(Kind::Upright), of(Kind::Level));
    if guides.is_empty() || guides.len() > MOST || upright > MOST_OF_A_KIND || level > MOST_OF_A_KIND { return Err(Refused::Count); }
    // (not a number is in no range)
    let on = |p: (f64, f64)| (0.0..=1.0).contains(&p.0) && (0.0..=1.0).contains(&p.1);
    if !guides.iter().all(|g| on(g.from) && on(g.to)) { return Err(Refused::Place); }
    let lines: Vec<Line> = guides.iter().map(|g| placed(g, size, flip, turns)).collect();
    if lines.iter().any(|l| (l.a.0 - l.b.0).hypot(l.a.1 - l.b.1) < 2.0 * SHORTEST) { return Err(Refused::Short); }
    let (two, four) = (lines.len() >= 2, upright == 2 && level == 2);
    let moved = [two && upright > 0, two && level > 0, true, four, four && lens.is_none()];
    let found = solve(&lines, moved, lens.filter(|l| l.is_finite()).unwrap_or(LENS).clamp(LENSES.0, LENSES.1));
    let m = correction(&found.perspective, found.straighten);
    let held = lines.iter().all(|l| off(l, &m).abs().to_degrees() <= HELD);
    let full = found.perspective.vertical.abs() >= 100.0 || found.perspective.horizontal.abs() >= 100.0;
    if !held { return Err(if full { Refused::Stretch } else { Refused::Apart }); }
    let g = Geometry { flip, turns, perspective: found.perspective, straighten: found.straighten, crop: None };
    if Frame::new(size.0, size.1, &g).stretch() > MOST_STRETCH { return Err(Refused::Stretch); }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // a made-up building in front of a camera turned by known angles: a place
    // on its wall, seen in the photo (fractions)
    struct Camera { pitch: f64, yaw: f64, roll: f64, lens: f64, size: (f64, f64) }
    impl Camera {
        fn sees(&self, x: f64, y: f64) -> (f64, f64) {
            let (x, y, z) = (x, y, 4.0);
            let (s, c) = self.yaw.to_radians().sin_cos();
            let (x, z) = (x * c - z * s, x * s + z * c);
            let (s, c) = self.pitch.to_radians().sin_cos();
            let (y, z) = (y * c + z * s, z * c - y * s);
            let (s, c) = self.roll.to_radians().sin_cos();
            let (x, y) = ((x * c - y * s) / z * self.lens, (x * s + y * c) / z * self.lens);
            let half = self.size.0.max(self.size.1) / 2.0;
            (x * half / self.size.0 + 0.5, y * half / self.size.1 + 0.5)
        }
        // the building's line through two places on its wall, as far as it is
        // in the photo, its ends each up to half a pixel out
        fn line(&self, kind: Kind, a: (f64, f64), b: (f64, f64), hand: [f64; 4]) -> Option<Guide> {
            let (a, b) = (self.sees(a.0, a.1), self.sees(b.0, b.1));
            let to = |p: (f64, f64), x: f64, y: f64| (p.0 + x / self.size.0, p.1 + y / self.size.1);
            let g = Guide { kind, from: to(a, hand[0], hand[1]), to: to(b, hand[2], hand[3]) };
            [g.from.0, g.from.1, g.to.0, g.to.1].iter().all(|v| (0.0..=1.0).contains(v)).then_some(g)
        }
        // how far any line of the wall is from upright or level in the result
        fn worst(&self, f: &Found) -> f64 {
            let frame = Frame::new(self.size.0, self.size.1, &Geometry { perspective: f.perspective, straighten: f.straighten, ..Default::default() });
            let px = |x: f64, y: f64| { let p = self.sees(x, y); let p = frame.from_source(p.0, p.1); (p.0 * self.size.0, p.1 * self.size.1) };
            let mut worst = 0f64;
            for i in -4..=4 {
                let at = f64::from(i) / 4.0;
                let (a, b) = (px(at, -0.8), px(at, 0.8));
                worst = worst.max(((b.0 - a.0) / (b.1 - a.1)).atan().to_degrees().abs());
                let (a, b) = (px(-0.8, at), px(0.8, at));
                worst = worst.max(((b.1 - a.1) / (b.0 - a.0)).atan().to_degrees().abs());
            }
            worst
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(600))]

        // done when: made-up buildings of a known lean, corrected to 0.2 degrees
        #[test]
        fn a_building_stands_up_to_a_fifth_of_a_degree(pitch in -20.0..20.0f64, yaw in -20.0..20.0f64, roll in -12.0..12.0f64, lens in 1.2..3.0f64, wide in any::<bool>(), told in any::<bool>(), hand in prop::array::uniform16(-0.5..0.5f64)) {
            let size = if wide { (4000.0, 3000.0) } else { (3000.0, 4000.0) };
            let camera = Camera { pitch, yaw, roll, lens, size };
            let h = |i: usize| [hand[i], hand[i + 1], hand[i + 2], hand[i + 3]];
            let (x, y) = (0.9, 0.9);
            let lines = [camera.line(Kind::Upright, (-x, -y), (-x, y), h(0)), camera.line(Kind::Upright, (x, -y), (x, y), h(4)),
                camera.line(Kind::Level, (-x, -y), (x, -y), h(8)), camera.line(Kind::Level, (-x, y), (x, y), h(12))];
            let Some(lines) = lines.into_iter().collect::<Option<Vec<_>>>() else { return Ok(()) };
            match follow(&lines, size, false, 0, told.then_some(lens)) {
                Ok(f) => { let worst = camera.worst(&f); prop_assert!(worst <= 0.2, "{worst} with {f:?}"); }
                // only for a real stretch
                Err(e) => prop_assert!(e == Refused::Stretch && pitch.abs().max(yaw.abs()) > 10.0, "{e:?}"),
            }
            // two uprights and a level: the wall's uprights and that level
            if let Ok(f) = follow(&lines[..3], size, false, 0, Some(lens)) { prop_assert!(camera.worst(&f) <= 0.35); }
        }

        // threat: numbers made to break the sums
        #[test]
        fn any_numbers_at_all_give_an_answer_that_can_be_drawn(lines in prop::collection::vec((any::<bool>(), prop::array::uniform4(prop_oneof![8 => 0.0..=1.0f64, 1 => any::<f64>()])), 0..6), flip in any::<bool>(), turns in 0u8..4, lens in prop::option::of(any::<f64>())) {
            let guides: Vec<Guide> = lines.iter().map(|(u, v)| Guide { kind: if *u { Kind::Upright } else { Kind::Level }, from: (v[0], v[1]), to: (v[2], v[3]) }).collect();
            if let Ok(f) = follow(&guides, (1200.0, 900.0), flip, turns, lens) {
                f.perspective.check().unwrap();
                prop_assert!(f.straighten.abs() <= 45.0);
                let frame = Frame::new(1200.0, 900.0, &Geometry { flip, turns, perspective: f.perspective, straighten: f.straighten, crop: None });
                prop_assert!(frame.stretch() <= 4.0);
            }
        }
    }

    fn guide(kind: Kind, a: (f64, f64), b: (f64, f64)) -> Guide { Guide { kind, from: a, to: b } }
    const SIZE: (f64, f64) = (1600.0, 1000.0);

    #[test]
    fn one_line_alone_straightens() {
        // 100 pixels to the side over 800 down
        let f = follow(&[guide(Kind::Upright, (0.5, 0.1), (0.5625, 0.9))], SIZE, false, 0, None).unwrap();
        assert!(f.perspective.is_none() && (f.straighten - (0.125f64).atan().to_degrees()).abs() < 1e-3, "{f:?}");
        let f = follow(&[guide(Kind::Level, (0.1, 0.5), (0.6, 0.58))], SIZE, false, 0, None).unwrap();
        assert!(f.perspective.is_none() && (f.straighten + (0.1f64).atan().to_degrees()).abs() < 1e-3, "{f:?}");
        // and two of a kind leave the other slider alone
        let f = follow(&[guide(Kind::Upright, (0.3, 0.1), (0.2, 0.9)), guide(Kind::Upright, (0.7, 0.1), (0.78, 0.9))], SIZE, false, 0, None).unwrap();
        assert!(f.perspective.horizontal == 0.0 && f.perspective.vertical > 5.0 && f.perspective.skew == 0.0, "{f:?}");
    }

    #[test]
    fn the_same_lines_hold_however_the_photo_is_turned() {
        let lines = [guide(Kind::Upright, (0.3, 0.1), (0.2, 0.9)), guide(Kind::Upright, (0.7, 0.1), (0.78, 0.9)), guide(Kind::Level, (0.2, 0.3), (0.8, 0.27))];
        let plain = follow(&lines, SIZE, false, 0, None).unwrap();
        let swapped = lines.map(|g| Guide { kind: if g.kind == Kind::Upright { Kind::Level } else { Kind::Upright }, ..g });
        let turned = follow(&swapped, SIZE, false, 1, None).unwrap();
        let near = |a: Perspective, b: Perspective| (a.vertical - b.vertical).abs() < 0.01 && (a.horizontal - b.horizontal).abs() < 0.01;
        assert!(near(turned.perspective, plain.perspective.turned()) && (turned.straighten - plain.straighten).abs() < 0.01, "{plain:?} {turned:?}");
        let mirrored = follow(&lines, SIZE, true, 0, None).unwrap();
        assert!(near(mirrored.perspective, plain.perspective.mirrored()) && (mirrored.straighten + plain.straighten).abs() < 0.01);
        assert_eq!(kind((0.5, 0.1), (0.55, 0.9), SIZE, 0), Kind::Upright);
        assert_eq!(kind((0.5, 0.1), (0.55, 0.9), SIZE, 1), Kind::Level);
    }

    #[test]
    fn lines_that_cannot_hold_are_refused_in_words() {
        let u = |a, b| guide(Kind::Upright, a, b);
        let l = |a, b| guide(Kind::Level, a, b);
        let ask = |lines: &[Guide]| follow(lines, SIZE, false, 0, None).unwrap_err();
        assert_eq!(ask(&[]), Refused::Count);
        assert_eq!(ask(&[u((0.1, 0.1), (0.1, 0.9)), u((0.5, 0.1), (0.5, 0.9)), u((0.9, 0.1), (0.9, 0.9))]), Refused::Count);
        assert_eq!(ask(&[u((0.1, f64::NAN), (0.1, 0.9))]), Refused::Place);
        assert_eq!(ask(&[u((0.1, 0.1), (0.1, 1.2))]), Refused::Place);
        assert_eq!(ask(&[u((0.5, 0.5), (0.5, 0.5))]), Refused::Short);
        // uprights that cross in the photo; all through one point
        assert!(matches!(ask(&[u((0.3, 0.1), (0.6, 0.9)), u((0.6, 0.1), (0.3, 0.9))]), Refused::Stretch | Refused::Apart));
        assert!(matches!(ask(&[u((0.5, 0.5), (0.45, 0.9)), u((0.5, 0.5), (0.55, 0.9)), l((0.5, 0.5), (0.9, 0.45)), l((0.5, 0.5), (0.9, 0.55))]), Refused::Stretch | Refused::Apart));
        // nearly so: it could be done, by stretching too far
        assert_eq!(ask(&[u((0.45, 0.02), (0.2, 0.98)), u((0.55, 0.02), (0.8, 0.98))]), Refused::Stretch);
        // within the sliders' reach, and still a corner more than four times as large
        let g = Geometry { perspective: Perspective { vertical: 80.0, horizontal: 80.0, lens: 8.0, ..Default::default() }, ..Default::default() };
        let f = Frame::new(SIZE.0, SIZE.1, &g);
        assert!(f.stretch() > 4.0);
        let drawn = |kind, a: (f64, f64), b: (f64, f64)| guide(kind, f.to_source(a.0, a.1), f.to_source(b.0, b.1));
        let lines = [drawn(Kind::Upright, (0.1, 0.1), (0.1, 0.9)), drawn(Kind::Upright, (0.9, 0.1), (0.9, 0.9)), drawn(Kind::Level, (0.1, 0.1), (0.9, 0.1))];
        assert_eq!(follow(&lines, SIZE, false, 0, Some(8.0)), Err(Refused::Stretch));
    }
}
