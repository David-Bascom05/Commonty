//! The text of a page, with where each character is (9.4): the content stream is run for its text operators
//! only. The positions are in the page's user space; `PageText::lines` reads them into lines of words for
//! selecting and searching, and `Page::to_view` turns a place into where it is on the page as shown.
use crate::cancel::Cancel;
use crate::content::{operations, Op};
use crate::document::Document;
use crate::error::Result;
use crate::font::Font;
use crate::layers::{self, Layers, Marked};
use crate::object::{Dict, Name, ObjId, Object};
use crate::page::Page;
use std::collections::HashMap;
use std::sync::Arc;

/// A 2D transform `[a b c d e f]` (8.3.4): x' = a x + c y + e, y' = b x + d y + f
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat(pub [f64; 6]);

impl Mat {
    pub const ID: Mat = Mat([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    /// `self` first, then `o` (the order of `cm`: the new matrix is applied before the old)
    pub fn then(self, o: Mat) -> Mat {
        let (a, b) = (self.0, o.0);
        Mat([
            a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3],
            a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3],
            a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5],
        ])
    }
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let m = self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }
    /// How much it scales lengths
    pub fn scale(&self) -> f64 {
        (self.0[0] * self.0[3] - self.0[1] * self.0[2]).abs().sqrt()
    }
    fn from_ops(op: &Op) -> Mat {
        Mat([op.num(0), op.num(1), op.num(2), op.num(3), op.num(4), op.num(5)])
    }
}

/// One character on a page: what it reads as, where its baseline starts and ends in user space, and its size
#[derive(Clone, Debug, PartialEq)]
pub struct TextGlyph {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
    pub size: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageText {
    pub glyphs: Vec<TextGlyph>,
}

/// A line of text: its characters in reading order
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub glyphs: Vec<TextGlyph>,
}

impl Line {
    /// The box of the line on the page as shown: `[left, top, right, bottom]` in points from the top left
    pub fn view_box(&self, page: &Page) -> [f64; 4] {
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for g in &self.glyphs {
            // from a fifth of the size below the baseline to four fifths above it
            for (x, y) in [(g.x0, g.y - 0.2 * g.size), (g.x1, g.y + 0.8 * g.size)] {
                let (vx, vy) = page.to_view(x, y);
                b = [b[0].min(vx), b[1].min(vy), b[2].max(vx), b[3].max(vy)];
            }
        }
        b
    }
}

impl PageText {
    /// Lines by baseline, left to right, top to bottom (the page as it stands: y up), words apart by a gap of
    /// a quarter of the size
    pub fn lines(&self) -> Vec<Line> {
        let mut order: Vec<&TextGlyph> = self.glyphs.iter().collect();
        // stable: glyphs shown in the order of the stream keep it where they sit at one place
        order.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(std::cmp::Ordering::Equal));
        let mut lines: Vec<Vec<&TextGlyph>> = vec![];
        for g in order {
            match lines.last_mut() {
                Some(l) if (l[0].y - g.y).abs() <= 0.3 * g.size.max(l[0].size) => l.push(g),
                _ => lines.push(vec![g]),
            }
        }
        lines
            .into_iter()
            .map(|mut l| {
                l.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal));
                let mut text = String::new();
                let mut end: Option<f64> = None;
                for g in &l {
                    if let Some(e) = end {
                        if g.x0 - e > 0.25 * g.size && !text.ends_with(' ') && !g.text.starts_with(' ') {
                            text.push(' ');
                        }
                    }
                    text.push_str(&g.text);
                    end = Some(g.x1);
                }
                Line { text, glyphs: l.into_iter().cloned().collect() }
            })
            .collect()
    }

    /// All the text, a line to a line
    pub fn plain(&self) -> String {
        self.lines().into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n")
    }
}

// what `q` keeps of the text state: the matrix, size, character and word spacing, scale, leading and font
type Saved = (Mat, f64, f64, f64, f64, f64, Option<Arc<Font>>);

struct TextState {
    font: Option<Arc<Font>>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    tm: Mat,
    tlm: Mat,
}

struct Run<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    fonts: HashMap<ObjId, Arc<Font>>,
    out: Vec<TextGlyph>,
    ops_left: u64,
    layers: Layers,
    // within a layer that is not shown
    off: bool,
}

const MAX_GLYPHS: usize = 2_000_000;

impl Document {
    /// The text of a page, but for the layers that are not shown
    pub fn page_text(&self, page: &Page, cancel: &Cancel) -> Result<PageText> {
        let mut run = Run { doc: self, cancel, fonts: HashMap::new(), out: vec![], ops_left: self.limits().operators, layers: Layers::of(self), off: false };
        let data = self.page_content(page, cancel)?;
        let res = self.dict_get(&page.dict, "Resources").map(|r| r.as_dict().cloned().unwrap_or_default()).unwrap_or_default();
        run.go(&data, &res, Mat::ID, 0)?;
        Ok(PageText { glyphs: run.out })
    }

    /// The bytes of a page's content streams, undone and joined
    pub fn page_content(&self, page: &Page, cancel: &Cancel) -> Result<Vec<u8>> {
        let Some(c) = page.dict.get(&Name::new("Contents")) else { return Ok(vec![]) };
        let c = self.resolve(c);
        let parts: Vec<Arc<Object>> = match &*c {
            Object::Array(a) => a.iter().take(1 << 16).map(|o| self.resolve(o)).collect(),
            _ => vec![c.clone()],
        };
        let mut out = vec![];
        for p in parts {
            if matches!(&*p, Object::Stream(_)) {
                // a stream that cannot be decoded is left out, the rest is the page
                if let Ok(mut b) = self.stream_data(&p, cancel) {
                    out.append(&mut b);
                    out.push(b'\n');
                }
            }
            if out.len() > self.limits().page_bytes {
                return Err(crate::Error::Limit("page content"));
            }
        }
        Ok(out)
    }
}

impl Run<'_> {
    fn font(&mut self, res: &Dict, name: &Name) -> Option<Arc<Font>> {
        let fonts = self.doc.dict_get(res, "Font")?;
        let entry = fonts.as_dict()?.get(name)?;
        if let Object::Ref(r) = entry {
            if let Some(f) = self.fonts.get(r) {
                return Some(f.clone());
            }
        }
        let obj = self.doc.resolve(entry);
        let f = Arc::new(Font::load(self.doc, obj.as_dict()?, self.cancel));
        if let Object::Ref(r) = entry {
            if self.fonts.len() < 1024 {
                self.fonts.insert(*r, f.clone());
            }
        }
        Some(f)
    }

    fn go(&mut self, data: &[u8], res: &Dict, base: Mat, depth: usize) -> Result<()> {
        let ops = operations(data, self.ops_left, self.doc.limits().nesting, self.cancel)?;
        self.ops_left = self.ops_left.saturating_sub(ops.len() as u64);
        let mut ctm = base;
        let mut stack: Vec<Saved> = vec![];
        let mut t = TextState { font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, tm: Mat::ID, tlm: Mat::ID };
        let (was, mut marked) = (self.off, Marked::default());
        for op in &ops {
            if self.out.len() > MAX_GLYPHS {
                return Err(crate::Error::Limit("characters on a page"));
            }
            match op.operator.as_slice() {
                b"q" => { if stack.len() < 256 { stack.push((ctm, t.size, t.tc, t.tw, t.th, t.tl, t.font.clone())); } }
                b"Q" => { if let Some((m, s, c, w, h, l, f)) = stack.pop() { ctm = m; t.size = s; t.tc = c; t.tw = w; t.th = h; t.tl = l; t.font = f; } }
                b"cm" => ctm = Mat::from_ops(op).then(ctm),
                b"BT" => { t.tm = Mat::ID; t.tlm = Mat::ID }
                b"Tf" => {
                    if let Some(n) = op.operands.first().and_then(Object::as_name) { t.font = self.font(res, n); }
                    t.size = op.num(1);
                }
                b"Tc" => t.tc = op.num(0),
                b"Tw" => t.tw = op.num(0),
                b"Tz" => t.th = op.num(0) / 100.0,
                b"TL" => t.tl = op.num(0),
                b"Ts" => t.rise = op.num(0),
                b"Td" => { t.tlm = Mat([1.0, 0.0, 0.0, 1.0, op.num(0), op.num(1)]).then(t.tlm); t.tm = t.tlm }
                b"TD" => { t.tl = -op.num(1); t.tlm = Mat([1.0, 0.0, 0.0, 1.0, op.num(0), op.num(1)]).then(t.tlm); t.tm = t.tlm }
                b"Tm" => { t.tlm = Mat::from_ops(op); t.tm = t.tlm }
                b"T*" => { t.tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -t.tl]).then(t.tlm); t.tm = t.tlm }
                b"Tj" => { if let Some(Object::String(s)) = op.operands.first() { self.show(&mut t, &s.bytes, ctm); } }
                b"'" => {
                    t.tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -t.tl]).then(t.tlm);
                    t.tm = t.tlm;
                    if let Some(Object::String(s)) = op.operands.first() { self.show(&mut t, &s.bytes, ctm); }
                }
                b"\"" => {
                    t.tw = op.num(0);
                    t.tc = op.num(1);
                    t.tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -t.tl]).then(t.tlm);
                    t.tm = t.tlm;
                    if let Some(Object::String(s)) = op.operands.get(2) { self.show(&mut t, &s.bytes, ctm); }
                }
                b"TJ" => {
                    if let Some(Object::Array(a)) = op.operands.first() {
                        for item in a {
                            match item {
                                Object::String(s) => self.show(&mut t, &s.bytes, ctm),
                                o => {
                                    if let Some(n) = o.as_f64() {
                                        let tx = -n / 1000.0 * t.size * t.th;
                                        t.tm = Mat([1.0, 0.0, 0.0, 1.0, tx, 0.0]).then(t.tm);
                                    }
                                }
                            }
                        }
                    }
                }
                b"BMC" => marked.begin(false),
                b"BDC" => {
                    let layer = layers::named(self.doc, res, &op.operands);
                    marked.begin(self.layers.hides(self.doc, layer.as_ref()));
                    self.off = was || marked.hides();
                }
                b"EMC" => {
                    marked.end();
                    self.off = was || marked.hides();
                }
                b"Do" if self.off => {}
                b"Do" if depth < self.doc.limits().form_depth => {
                    if let Some(n) = op.operands.first().and_then(Object::as_name) {
                        self.form(res, n, ctm, depth)?;
                    }
                }
                _ => {}
            }
        }
        self.off = was;
        Ok(())
    }

    fn form(&mut self, res: &Dict, name: &Name, ctm: Mat, depth: usize) -> Result<()> {
        let Some(xo) = self.doc.dict_get(res, "XObject") else { return Ok(()) };
        let Some(entry) = xo.as_dict().and_then(|d| d.get(name)) else { return Ok(()) };
        let obj = self.doc.resolve(entry);
        let Object::Stream(s) = &*obj else { return Ok(()) };
        if self.layers.hides(self.doc, s.dict.get(&Name::new("OC"))) {
            return Ok(());
        }
        if self.doc.dict_get(&s.dict, "Subtype").and_then(|o| o.as_name().map(|n| n == "Form")) != Some(true) {
            return Ok(());
        }
        let m = self.doc.dict_get(&s.dict, "Matrix").and_then(|m| {
            let a = m.as_array()?;
            let v: Vec<f64> = a.iter().take(6).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
            (v.len() == 6).then(|| Mat([v[0], v[1], v[2], v[3], v[4], v[5]]))
        });
        let inner = m.unwrap_or(Mat::ID).then(ctm);
        let own = self.doc.dict_get(&s.dict, "Resources").and_then(|r| r.as_dict().cloned());
        let Ok(data) = self.doc.stream_data(&obj, self.cancel) else { return Ok(()) };
        self.go(&data, own.as_ref().unwrap_or(res), inner, depth + 1)
    }

    fn show(&mut self, t: &mut TextState, s: &[u8], ctm: Mat) {
        let Some(font) = t.font.clone() else { return };
        for g in font.glyphs(s) {
            let w = g.width / 1000.0;
            let adv = w * t.size * t.th;
            let m = Mat([t.size * t.th, 0.0, 0.0, t.size, 0.0, t.rise]).then(t.tm).then(ctm);
            let (x0, y) = m.apply(0.0, 0.0);
            let (x1, _) = m.apply(w, 0.0);
            let size = Mat([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]).then(t.tm).then(ctm).scale() * t.size;
            if !self.off && !g.text.is_empty() && self.out.len() <= MAX_GLYPHS {
                self.out.push(TextGlyph { text: g.text.clone(), x0, x1, y, size });
            }
            let tx = adv + (t.tc + if g.space { t.tw } else { 0.0 }) * t.th;
            t.tm = Mat([1.0, 0.0, 0.0, 1.0, tx, 0.0]).then(t.tm);
        }
    }
}
