//! Words laid out: shaped by HarfBuzz's rules, several lines, each letter from
//! the font asked for or the first of one fixed order that has it, so every
//! device takes the same. Lengths are pixels, y goes down, the box's top left
//! is 0, 0. The window's engine sets a line the same way: the font's own rise
//! and fall, centred in the line's height.
use crate::{bytes, families, Bytes, Kind, Shelf, Where};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder, Tag};
use rustybuzz::{shape, Direction, Face, Feature, UnicodeBuffer, Variation};

/// The most letters laid out at once, and lines
pub const MOST: usize = 2000;
const LINES: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align { #[default] Left, Middle, Right }

#[derive(Clone, Debug, PartialEq)]
pub struct Style<'a> {
    pub font: &'a str,
    pub weight: u16,
    /// pixels to the em
    pub size: f32,
    pub align: Align,
    /// a line's height, in ems
    pub line: f32,
    /// more room after each letter, in ems
    pub spacing: f32,
    /// bent round a circle: 1 a whole one with the middle up, -1 down
    pub curve: f32,
}

/// A piece of an outline, in pixels
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step { To(f32, f32), Line(f32, f32), Quad(f32, f32, f32, f32), Cubic(f32, f32, f32, f32, f32, f32), Close }

/// Words in their place, ready to be drawn
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub width: f32,
    pub height: f32,
    pub(crate) steps: Vec<Step>,
    /// letters no font on this device has; they are left out
    pub missing: Vec<char>,
    /// the large fonts that would draw what is missing or asked for, not here yet
    pub wanted: Vec<&'static str>,
    /// the font drawn instead of the one asked for, which is not here
    pub instead: Option<&'static str>,
}

/// The fonts a letter is looked for in when the one asked for lacks it, in
/// this order on every device
const ORDER: [&str; 6] = ["inter", "heebo", "cairo", "noto-sans-sc", "noto-sans-jp", "noto-sans-kr"];

fn kana(c: char) -> bool { matches!(c, '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}') }
fn hangul(c: char) -> bool { matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}') }
fn han(c: char) -> bool { matches!(c, '\u{2e80}'..='\u{303f}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff65}' | '\u{20000}'..='\u{3ffff}') }
fn arabic(c: char) -> bool { matches!(c, '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}') }
// written right to left: letters, not the digits among them
fn leftward(c: char) -> bool { (arabic(c) && !matches!(c, '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}')) || matches!(c, '\u{590}'..='\u{5ff}' | '\u{fb1d}'..='\u{fb4f}') }
// goes on with the letter before it, in that one's font
fn joined(c: char) -> bool { matches!(c, '\u{300}'..='\u{36f}' | '\u{200c}'..='\u{200f}' | '\u{591}'..='\u{5c7}' | '\u{64b}'..='\u{65f}' | '\u{3099}'..='\u{309a}' | '\u{fe00}'..='\u{fe0f}') }

// the alphabet a letter is of: a font may set each by rules of its own, so a
// stretch shaped at once has one
fn alphabet(c: char) -> u8 {
    match c {
        _ if !c.is_alphabetic() => 0,
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => 2,
        '\u{400}'..='\u{52f}' => 3,
        _ if leftward(c) => 4,
        _ if kana(c) || han(c) => 5,
        _ if hangul(c) => 6,
        _ => 1,
    }
}

/// The font the nearest to one that is not here: of its kind, with the app
fn nearest(id: &str) -> &'static str {
    let kind = crate::family(id).map_or(Kind::Sans, |f| f.kind);
    families().iter().find(|f| f.kind == kind && matches!(f.files[0].at, Where::Here(_))).map_or("public-sans", |f| f.id)
}

struct Open<'a> { face: Face<'a>, per: f32 }

fn open(b: &Bytes, weight: u16, size: f32) -> Option<Open<'_>> {
    let mut face = Face::from_slice(b, 0)?;
    face.set_variations(&[Variation { tag: Tag::from_bytes(b"wght"), value: f32::from(weight) }]);
    let per = size / face.units_per_em() as f32;
    Some(Open { face, per })
}

struct Pen<'a> { steps: &'a mut Vec<Step>, x: f32, y: f32, per: f32 }
impl OutlineBuilder for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) { let p = self.at(x, y); self.steps.push(Step::To(p.0, p.1)); }
    fn line_to(&mut self, x: f32, y: f32) { let p = self.at(x, y); self.steps.push(Step::Line(p.0, p.1)); }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) { let (c, p) = (self.at(a, b), self.at(x, y)); self.steps.push(Step::Quad(c.0, c.1, p.0, p.1)); }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.at(a, b), self.at(c, d), self.at(x, y));
        self.steps.push(Step::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
    }
    fn close(&mut self) { self.steps.push(Step::Close); }
}
impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) { (self.x + x * self.per, self.y - y * self.per) }
}

impl Step {
    /// The same with every place moved by `f`
    pub fn map(self, f: impl Fn(f32, f32) -> (f32, f32)) -> Step {
        match self {
            Step::To(x, y) => { let p = f(x, y); Step::To(p.0, p.1) }
            Step::Line(x, y) => { let p = f(x, y); Step::Line(p.0, p.1) }
            Step::Quad(a, b, x, y) => { let (c, p) = (f(a, b), f(x, y)); Step::Quad(c.0, c.1, p.0, p.1) }
            Step::Cubic(a, b, c, d, x, y) => { let (q, r, p) = (f(a, b), f(c, d), f(x, y)); Step::Cubic(q.0, q.1, r.0, r.1, p.0, p.1) }
            Step::Close => Step::Close,
        }
    }
}

/// `text` in `style`, with the fonts here and those on `shelf`. An error for
/// numbers that cannot be drawn; a letter nobody has is said, not an error
pub fn lay(text: &str, style: &Style, shelf: &dyn Shelf) -> Result<Laid, String> {
    let ok = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
    if !ok(style.size, 1.0, 8192.0) || !ok(style.line, 0.5, 4.0) || !ok(style.spacing, -0.2, 2.0) || !ok(style.curve, -1.0, 1.0) { return Err("words with a bad style".into()); }
    if text.chars().count() > MOST || text.split('\n').count() > LINES { return Err("too many words at once".into()); }
    let mut out = Laid::default();
    // the fonts looked in, the one asked for first
    let mut names: Vec<&str> = Vec::new();
    let mut held: Vec<Bytes> = Vec::new();
    let weight = |id: &str| crate::family(id).map_or(style.weight, |f| f.weight(style.weight));
    let mut order = ORDER;
    if text.chars().any(kana) { order.swap(3, 4); }
    let first = match bytes(style.font, style.weight, shelf) {
        Some(b) => { held.push(b); style.font }
        None => {
            if let Some(f) = crate::family(style.font) { out.wanted.push(f.id); }
            let n = nearest(style.font);
            out.instead = Some(n);
            held.extend(bytes(n, style.weight, shelf));
            n
        }
    };
    names.push(first);
    for id in order {
        if id == first { continue; }
        // a large one is read only for letters that need it
        let needed = match id { "noto-sans-sc" | "noto-sans-jp" => text.chars().any(|c| han(c) || kana(c)), "noto-sans-kr" => text.chars().any(hangul), _ => true };
        if !needed { continue; }
        if let Some(b) = bytes(id, style.weight, shelf) { names.push(id); held.push(b); }
    }
    let fonts: Vec<Option<Open>> = held.iter().zip(&names).map(|(b, id)| open(b, weight(id), style.size)).collect();
    let main = fonts.first().and_then(Option::as_ref).ok_or("the font does not read")?;
    let (up, down) = (f32::from(main.face.ascender()) * main.per, -f32::from(main.face.descender()) * main.per);
    let high = style.line * style.size;
    let rise = (high - (up + down)) / 2.0 + up; // from a line's top to its baseline

    // each line: its glyphs' steps with the place of each one's middle, and how wide it is
    struct Glyph { from: usize, to: usize, middle: f32 }
    let mut lines: Vec<(Vec<Glyph>, f32)> = Vec::new();
    let mut steps = Vec::new();
    for (n, line) in text.split('\n').enumerate() {
        let base = rise + high * n as f32;
        let (mut glyphs, mut x) = (Vec::new(), 0.0f32);
        for (part, font, rtl) in parts(line.trim_end_matches('\r'), &fonts, &mut out.missing) {
            let Some(f) = fonts.get(font).and_then(Option::as_ref) else { continue };
            let mut b = UnicodeBuffer::new();
            b.push_str(&part);
            b.guess_segment_properties();
            b.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
            let spaced = if part.chars().any(arabic) { 0.0 } else { style.spacing * style.size };
            // letters set apart are not joined into one
            let off = |t: &[u8; 4]| Feature::new(Tag::from_bytes(t), 0, ..);
            let features = if spaced != 0.0 { vec![off(b"liga"), off(b"clig")] } else { vec![] };
            let made = shape(&f.face, &features, b);
            for (i, p) in made.glyph_infos().iter().zip(made.glyph_positions()) {
                let from = steps.len();
                let step = p.x_advance as f32 * f.per;
                if let Ok(id) = u16::try_from(i.glyph_id) {
                    let mut pen = Pen { steps: &mut steps, x: x + p.x_offset as f32 * f.per, y: base - p.y_offset as f32 * f.per, per: f.per };
                    f.face.outline_glyph(GlyphId(id), &mut pen);
                }
                if steps.len() > from { glyphs.push(Glyph { from, to: steps.len(), middle: x + step / 2.0 }); }
                x += step + if step != 0.0 { spaced } else { 0.0 };
            }
        }
        // no room after the last letter
        lines.push((glyphs, (x - if x > 0.0 { style.spacing * style.size } else { 0.0 }).max(0.0)));
    }
    out.width = lines.iter().map(|l| l.1).fold(0.0, f32::max);
    out.height = high * lines.len() as f32;
    for (glyphs, wide) in &mut lines {
        let by = match style.align { Align::Left => 0.0, Align::Middle => (out.width - *wide) / 2.0, Align::Right => out.width - *wide };
        for g in glyphs {
            g.middle += by;
            for s in &mut steps[g.from..g.to] { *s = s.map(|x, y| (x + by, y)); }
        }
    }
    if style.curve.abs() > 0.005 && out.width > 0.0 {
        // the middle line keeps its length: round a circle about a point under
        // the words (or over them), each letter turned whole
        let r = out.width / (style.curve.abs() * std::f32::consts::TAU);
        let (mid, up) = (out.height / 2.0, style.curve.signum());
        let turn = |a: f32, x: f32, y: f32| {
            let far = r + (mid - y) * up; // from the circle's middle
            let (s, c) = a.sin_cos();
            (x * c + far * s, if up > 0.0 { r - far * c + x * s } else { far * c - r - x * s })
        };
        let mut edge = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut hold = |p: (f32, f32)| edge = (edge.0.min(p.0), edge.1.min(p.1), edge.2.max(p.0), edge.3.max(p.1));
        for g in lines.iter().flat_map(|l| &l.0) {
            let a = (g.middle - out.width / 2.0) / r;
            for s in &mut steps[g.from..g.to] {
                *s = s.map(|x, y| turn(a, x - g.middle, y));
                match *s { Step::To(x, y) | Step::Line(x, y) | Step::Quad(_, _, x, y) | Step::Cubic(_, _, _, _, x, y) => hold((x, y)), Step::Close => {} }
            }
        }
        if edge.0 <= edge.2 {
            let pad = style.size * 0.1;
            for s in &mut steps { *s = s.map(|x, y| (x - edge.0 + pad, y - edge.1 + pad)); }
            (out.width, out.height) = (edge.2 - edge.0 + 2.0 * pad, edge.3 - edge.1 + 2.0 * pad);
        }
    }
    out.steps = steps;
    for &c in &out.missing {
        let id = if hangul(c) { "noto-sans-kr" } else if kana(c) { "noto-sans-jp" } else if han(c) { order[3] } else { continue };
        if !names.contains(&id) && !out.wanted.contains(&id) { out.wanted.push(id); }
    }
    Ok(out)
}

// a line cut where the font or the direction changes, in the order it is seen
fn parts(line: &str, fonts: &[Option<Open>], missing: &mut Vec<char>) -> Vec<(String, usize, bool)> {
    let chars: Vec<char> = line.chars().filter(|c| !c.is_control()).collect();
    let base = chars.iter().find(|c| c.is_alphabetic()).is_some_and(|c| leftward(*c));
    // spaces and signs go with the letters on both their sides, else with the line
    let strong: Vec<Option<bool>> = chars.iter().map(|&c| if leftward(c) { Some(true) } else if c.is_alphanumeric() { Some(false) } else { None }).collect();
    let way = |i: usize| strong[i].unwrap_or_else(|| {
        let before = strong[..i].iter().rev().flatten().next();
        let after = strong[i + 1..].iter().flatten().next();
        match (before, after) { (Some(a), Some(b)) if a == b => *a, _ => base }
    });
    let mut out: Vec<(String, usize, bool)> = Vec::new();
    let mut of = 0; // the alphabet of the last stretch, 0 until a letter says it
    for (i, &c) in chars.iter().enumerate() {
        let rtl = way(i);
        let has = |f: usize| fonts.get(f).and_then(Option::as_ref).is_some_and(|f| f.face.glyph_index(c).is_some());
        let last = out.last().map(|p| p.1);
        let font = match last {
            Some(l) if joined(c) => l,
            // a space stays in the font of the word before it
            Some(l) if c == ' ' && has(l) => l,
            _ => match (0..fonts.len()).find(|&f| has(f)) {
                Some(f) => f,
                None => { if !c.is_whitespace() && !missing.contains(&c) { missing.push(c); } continue }
            },
        };
        let a = alphabet(c);
        match out.last_mut() {
            Some(p) if p.1 == font && p.2 == rtl && (a == 0 || of == 0 || a == of) => { p.0.push(c); of = of.max(a); }
            _ => { out.push((c.to_string(), font, rtl)); of = a; }
        }
    }
    // stretches against the line's own way keep their inner order
    if base { out.reverse(); }
    let mut i = 0;
    while i < out.len() {
        let mut j = i;
        while j < out.len() && out[j].2 != base { j += 1; }
        if (j - i) > 1 { out[i..j].reverse(); }
        i = j.max(i + 1);
    }
    out
}
