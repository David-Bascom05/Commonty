//! The stickers that come with the app: each a few shapes in a square of 100,
//! from `stickers.json`, which is data and nothing else. Drawn here at any
//! size, by us for Commonty.
use commonty_fonts::{fill, Step};
use serde::Deserialize;
use std::sync::LazyLock;

/// One of a sticker's shapes: filled, or a line.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    /// "M x y", "L x y", "C a b c d x y", "Q a b x y", "Z", as SVG writes them
    d: String,
    color: String,
    /// a line this wide, with round ends, and not filled
    #[serde(default)]
    line: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Read { name: String, set: String, parts: Vec<Part> }

pub struct Shape {
    pub name: String,
    /// which set it is in, as it is shown
    pub set: String,
    parts: Vec<(Vec<Step>, [u8; 4], f32)>,
}

static ALL: LazyLock<Vec<Shape>> = LazyLock::new(|| read(include_str!("stickers.json")).unwrap_or_default());

fn read(json: &str) -> Result<Vec<Shape>, String> {
    let all: Vec<Read> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    all.into_iter().map(|r| {
        let parts = r.parts.iter().map(|p| Ok((path(&p.d).ok_or_else(|| format!("{}: a bad path", r.name))?, crate::a_colour(&p.color)?, p.line))).collect::<Result<_, String>>()?;
        Ok(Shape { name: r.name, set: r.set, parts })
    }).collect()
}

pub fn sets() -> &'static [Shape] { &ALL }
pub fn names() -> impl Iterator<Item = &'static str> { ALL.iter().map(|s| s.name.as_str()) }
pub(crate) fn shape(name: &str) -> Option<&'static Shape> { ALL.iter().find(|s| s.name == name) }

fn path(d: &str) -> Option<Vec<Step>> {
    let mut words = d.split_whitespace();
    let mut out = Vec::new();
    while let Some(w) = words.next() {
        let mut n = || words.next()?.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v / 100.0);
        out.push(match w {
            "M" => Step::To(n()?, n()?),
            "L" => Step::Line(n()?, n()?),
            "Q" => Step::Quad(n()?, n()?, n()?, n()?),
            "C" => Step::Cubic(n()?, n()?, n()?, n()?, n()?, n()?),
            "Z" => Step::Close,
            _ => return None,
        });
    }
    Some(out)
}

impl Shape {
    /// Painted over `out`, `to` taking a place in the square of 1 to pixels;
    /// `width` is how many that square is wide.
    pub(crate) fn paint(&self, out: &mut [[f32; 4]], w: usize, h: usize, to: impl Fn(f32, f32) -> (f32, f32), width: f32) {
        for (steps, color, line) in &self.parts {
            let steps: Vec<Step> = steps.iter().map(|s| s.map(&to)).collect();
            let cover = if *line > 0.0 { stroke(&steps, line / 200.0 * width, w, h) } else { fill(&steps, w, h) };
            let c = color.map(f32::from);
            for (o, a) in out.iter_mut().zip(&cover) {
                if *a > 0.0 { *o = crate::sticker::over(*o, [c[0], c[1], c[2], a * c[3] / 255.0]); }
            }
        }
    }
}

// a line with round ends: how near each pixel is to it
fn stroke(steps: &[Step], r: f32, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    let mut piece = |a: (f32, f32), b: (f32, f32)| {
        let x0 = (a.0.min(b.0) - r - 1.0).max(0.0) as usize;
        let x1 = ((a.0.max(b.0) + r + 2.0).max(0.0) as usize).min(w);
        let y0 = (a.1.min(b.1) - r - 1.0).max(0.0) as usize;
        let y1 = ((a.1.max(b.1) + r + 2.0).max(0.0) as usize).min(h);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx * dx + dy * dy;
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = if len > 0.0 { ((px * dx + py * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
                let v = (r + 0.5 - (px - dx * t).hypot(py - dy * t)).clamp(0.0, 1.0);
                let o = &mut out[y * w + x];
                if v > *o { *o = v; }
            }
        }
    };
    const N: usize = 24;
    for s in steps {
        match *s {
            Step::To(x, y) => { at = (x, y); start = at; }
            Step::Line(x, y) => { piece(at, (x, y)); at = (x, y); }
            Step::Close => { piece(at, start); at = start; }
            Step::Quad(a, b, x, y) => {
                let from = at;
                for i in 1..=N {
                    let t = i as f32 / N as f32;
                    let u = 1.0 - t;
                    let p = (u * u * from.0 + 2.0 * u * t * a + t * t * x, u * u * from.1 + 2.0 * u * t * b + t * t * y);
                    piece(at, p);
                    at = p;
                }
            }
            Step::Cubic(a, b, c, d, x, y) => {
                let from = at;
                for i in 1..=N {
                    let t = i as f32 / N as f32;
                    let u = 1.0 - t;
                    let (p0, p1, p2, p3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let p = (p0 * from.0 + p1 * a + p2 * c + p3 * x, p0 * from.1 + p1 * b + p2 * d + p3 * y);
                    piece(at, p);
                    at = p;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sticker_reads_and_is_named_once() {
        let all = read(include_str!("stickers.json")).unwrap();
        assert!(all.len() >= 30, "{}", all.len());
        let mut names: Vec<_> = all.iter().map(|s| &s.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }

    // data and nothing else: a file that asks for more is refused
    #[test]
    fn a_sticker_holds_no_more_than_shapes() {
        assert!(read(r##"[{"name":"a","set":"b","parts":[{"d":"M 0 0 L 9 9 Z","color":"#000000"}]}]"##).is_ok());
        for bad in [r##"[{"name":"a","set":"b","parts":[],"script":"x"}]"##, r##"[{"name":"a","set":"b","parts":[{"d":"M 0 0 url(x)","color":"#000000"}]}]"##,
            r##"[{"name":"a","set":"b","parts":[{"d":"M 0 0","color":"url(http://x)"}]}]"##] { assert!(read(bad).is_err(), "{bad}"); }
    }
}
