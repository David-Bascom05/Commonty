//! A page as a picture: the content stream is run against the rasteriser (8, 8.5). This first part draws paths,
//! colours (gray, RGB, CMYK), clips, strokes, line styles, constant alpha and form XObjects; text, pictures,
//! shadings and soft masks come next. Everything is bounded: the bitmap, the operator count, the form depth, the
//! graphics-state stack; it stops when asked.
use crate::cancel::Cancel;
use crate::content::{operations, Op};
use crate::document::Document;
use crate::error::{Error, Result};
use crate::font::Font;
use crate::function::Function;
use crate::image::{space, Space};
use crate::glyph::{outline, Cmd};
use crate::layers::{self, Layers, Marked};
use crate::object::{Dict, Name, ObjId, Object};
use crate::page::Page;
use std::collections::HashMap;
use std::sync::Arc;
use crate::raster::{coverage, stroke, Bitmap, Blend, Cap, Join, Mask, Path, Poly, Rule, Stroke};
use crate::text::Mat;

/// A tiling pattern: a cell of content repeated over the plane
struct Tile {
    obj: Object,
    matrix: Mat,
    bbox: [f64; 4],
    step: (f64, f64),
    /// an uncoloured pattern takes the colour set with it
    colour: Option<[u8; 3]>,
}

#[derive(Clone)]
struct Gs {
    ctm: Mat,
    fill: [u8; 3],
    stroke: [u8; 3],
    fa: f64,
    sa: f64,
    width: f64,
    cap: Cap,
    join: Join,
    miter: f64,
    dash: Vec<f64>,
    phase: f64,
    clip: Option<Mask>,
    font: Option<Arc<Font>>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
    mode: i64,
    pat: Option<Arc<(Shading, Mat)>>,
    tile: Option<Arc<Tile>>,
    fill_cs: Cs,
    stroke_cs: Cs,
    blend: Blend,
    /// the clip as it was before a soft mask was folded into it
    smask_from: Option<Option<Mask>>,
}

/// CMYK to RGB the plain way (the device's own conversion, 10.3.5)
pub fn cmyk(c: f64, m: f64, y: f64, k: f64) -> [u8; 3] {
    let f = |v: f64| ((1.0 - v.clamp(0.0, 1.0)) * (1.0 - k.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
    [f(c), f(m), f(y)]
}

fn gray(g: f64) -> [u8; 3] {
    let v = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [v, v, v]
}

fn rgb(r: f64, g: f64, b: f64) -> [u8; 3] {
    let f = |v: f64| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [f(r), f(g), f(b)]
}

/// A colour space the content paints in (8.6): the device ones, and the others as what they reduce to
#[derive(Clone)]
enum Cs {
    Gray,
    Rgb,
    Cmyk,
    Lab,
    /// Separation and DeviceN: tints through a function to the alternate space
    Tint(Box<Cs>, Option<Arc<Function>>, usize),
    Indexed(Box<Cs>, Arc<Vec<u8>>),
    Pattern,
}

impl Cs {
    fn comps(&self) -> usize {
        match self {
            Cs::Gray | Cs::Indexed(..) => 1,
            Cs::Rgb | Cs::Lab => 3,
            Cs::Cmyk => 4,
            Cs::Tint(_, _, n) => *n,
            Cs::Pattern => 0,
        }
    }

    /// The colour of `v` components; the starting colour of a space has all of them at their default
    fn colour(&self, v: &[f64]) -> [u8; 3] {
        let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
        match self {
            Cs::Gray => gray(g(0)),
            Cs::Rgb => rgb(g(0), g(1), g(2)),
            Cs::Cmyk => cmyk(g(0), g(1), g(2), g(3)),
            Cs::Lab => lab(g(0), g(1), g(2)),
            Cs::Tint(alt, f, n) => {
                let out = f.as_ref().filter(|_| *n == 1).map(|f| f.eval(g(0)));
                match out {
                    Some(o) if !o.is_empty() => alt.colour(&o),
                    // no function this can run: a tint is a darkness
                    _ => gray(1.0 - v.iter().copied().fold(0.0f64, f64::max)),
                }
            }
            Cs::Indexed(base, table) => {
                let n = base.comps().max(1);
                let i = (g(0).max(0.0) as usize).min(table.len() / n - 1);
                let c: Vec<f64> = table[i * n..i * n + n].iter().map(|b| *b as f64 / 255.0).collect();
                base.colour(&c)
            }
            Cs::Pattern => [0; 3],
        }
    }

    fn start(&self) -> [u8; 3] {
        match self {
            Cs::Tint(_, _, n) => self.colour(&vec![1.0; *n]),
            Cs::Cmyk => cmyk(0.0, 0.0, 0.0, 1.0),
            _ => self.colour(&[0.0, 0.0, 0.0]),
        }
    }
}

/// CIE L*a*b* (D50) to sRGB
fn lab(l: f64, a: f64, b: f64) -> [u8; 3] {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let f = |t: f64| if t * t * t > 0.008856 { t * t * t } else { (t - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (0.9642 * f(fx), f(fy), 0.8249 * f(fz));
    let lin = [3.1339 * x - 1.6169 * y - 0.4906 * z, -0.9788 * x + 1.9161 * y + 0.0335 * z, 0.0720 * x - 0.2290 * y + 1.4057 * z];
    let c = |v: f64| { let v = v.clamp(0.0, 1.0); if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 } };
    rgb(c(lin[0]), c(lin[1]), c(lin[2]))
}

/// The colour a number of components stands for: 1 gray, 3 RGB, 4 CMYK
fn by_count(op: &Op) -> Option<[u8; 3]> {
    // a pattern's name comes last and is not a component
    let n = op.operands.len() - usize::from(matches!(op.operands.last(), Some(Object::Name(_))));
    match n {
        1 => Some(gray(op.num(0))),
        3 => Some(rgb(op.num(0), op.num(1), op.num(2))),
        4 => Some(cmyk(op.num(0), op.num(1), op.num(2), op.num(3))),
        _ => None,
    }
}

/// An axial or radial shading (8.7.4.5), with its colours tabulated along the parameter
pub(crate) struct Shading {
    radial: bool,
    coords: Vec<f64>,
    extend: [bool; 2],
    lut: Vec<[u8; 3]>,
}

fn load_shading(doc: &Document, o: &Object) -> Option<Shading> {
    let o = doc.resolve(o);
    let d = match &*o {
        Object::Dict(d) => d.clone(),
        Object::Stream(s) => s.dict.clone(),
        _ => return None,
    };
    let kind = doc.dict_get(&d, "ShadingType")?.as_i64()?;
    if kind != 2 && kind != 3 {
        return None;
    }
    let sp: Space = space(doc, &*doc.dict_get(&d, "ColorSpace")?, &Cancel::new(), 0)?;
    let nums = |k: &str| doc.dict_get(&d, k).and_then(|a| a.as_array().map(|a| a.iter().filter_map(|x| doc.resolve(x).as_f64()).collect::<Vec<f64>>()));
    let coords = nums("Coords")?;
    if coords.len() != if kind == 2 { 4 } else { 6 } {
        return None;
    }
    let dom = nums("Domain").filter(|v| v.len() == 2).unwrap_or_else(|| vec![0.0, 1.0]);
    let extend = doc.dict_get(&d, "Extend").and_then(|a| a.as_array().map(|a| [a.first().map(|x| matches!(&*doc.resolve(x), Object::Bool(true))).unwrap_or(false), a.get(1).map(|x| matches!(&*doc.resolve(x), Object::Bool(true))).unwrap_or(false)])).unwrap_or([false, false]);
    let f = doc.dict_get(&d, "Function")?;
    let funcs: Vec<Function> = match &*f {
        Object::Array(a) => a.iter().take(32).filter_map(|x| Function::load(doc, x, 0)).collect(),
        _ => Function::load(doc, &f, 0).into_iter().collect(),
    };
    if funcs.is_empty() {
        return None;
    }
    let lut = (0..256).map(|i| {
        let t = dom[0] + (dom[1] - dom[0]) * i as f64 / 255.0;
        let comps: Vec<f64> = if funcs.len() == 1 { funcs[0].eval(t) } else { funcs.iter().map(|f| f.eval(t).first().copied().unwrap_or(0.0)).collect() };
        let mut c = comps;
        c.resize(sp.comps().max(c.len()), 0.0);
        sp.rgb(&c)
    }).collect();
    Some(Shading { radial: kind == 3, coords, extend, lut })
}

impl Shading {
    // the parameter 0..=1 at a point of shading space, or none outside it
    fn at(&self, x: f64, y: f64) -> Option<f64> {
        let c = &self.coords;
        let fix = |s: f64| if s < 0.0 { self.extend[0].then_some(0.0) } else if s > 1.0 { self.extend[1].then_some(1.0) } else { Some(s) };
        if !self.radial {
            let (dx, dy) = (c[2] - c[0], c[3] - c[1]);
            let den = dx * dx + dy * dy;
            if den == 0.0 {
                return None;
            }
            return fix(((x - c[0]) * dx + (y - c[1]) * dy) / den);
        }
        let (dx, dy, dr) = (c[3] - c[0], c[4] - c[1], c[5] - c[2]);
        let (px, py) = (x - c[0], y - c[1]);
        let a = dx * dx + dy * dy - dr * dr;
        let b = px * dx + py * dy + c[2] * dr;
        let cc = px * px + py * py - c[2] * c[2];
        let mut cands = [f64::NAN; 2];
        if a.abs() < 1e-12 {
            if b.abs() < 1e-12 {
                return None;
            }
            cands[0] = cc / (2.0 * b);
        } else {
            let disc = b * b - a * cc;
            if disc < 0.0 {
                return None;
            }
            let r = disc.sqrt();
            let (s1, s2) = ((b + r) / a, (b - r) / a);
            cands = if s1 > s2 { [s1, s2] } else { [s2, s1] };
        }
        cands.iter().filter(|s| s.is_finite() && c[2] + **s * dr >= 0.0).find_map(|s| fix(*s))
    }
}

/// How large pictures are drawn, by the offset of their bytes in the file
pub type Sizes = HashMap<usize, (f64, f64)>;

struct R<'a> {
    doc: &'a Document,
    cancel: &'a Cancel,
    bm: Bitmap,
    ops_left: u64,
    fonts: HashMap<ObjId, Arc<Font>>,
    base: Mat,
    t3_depth: usize,
    sm_depth: usize,
    text_clip: Vec<Poly>,
    layers: Arc<Layers>,
    // asked how large pictures are drawn, by where their bytes are: they are not read then
    sizes: Option<Sizes>,
}

impl Document {
    /// Draws `page` at `scale` pixels to the point (1.0 is 72 dpi): white paper and what the page paints
    pub fn render_page(&self, page: &Page, scale: f64, cancel: &Cancel) -> Result<Bitmap> {
        Ok(self.drawn(page, scale, None, 255, cancel)?.0)
    }

    /// The same with no paper under it: what the page paints, and clear where it paints nothing
    pub fn render_clear(&self, page: &Page, scale: f64, cancel: &Cancel) -> Result<Bitmap> {
        let mut on = self.drawn(page, scale, None, 255, cancel)?.0;
        let dark = self.drawn(page, scale, None, 0, cancel)?.0;
        // what is as light on black as on white covers all; paper that shines through is lighter by as much
        for (w, b) in on.data.chunks_exact_mut(4).zip(dark.data.chunks_exact(4)) {
            let through = (0..3).map(|k| w[k].saturating_sub(b[k])).min().unwrap_or(0);
            let covers = 255 - i32::from(through);
            for v in &mut w[..3] {
                *v = if covers == 0 { 0 } else { ((i32::from(*v) - i32::from(through)) * 255 / covers).clamp(0, 255) as u8 };
            }
            w[3] = covers as u8;
        }
        Ok(on)
    }

    /// How large `page` draws each of its pictures at most, in points across and down the picture, by the offset of
    /// the picture's bytes in the file
    pub fn picture_sizes(&self, page: &Page, cancel: &Cancel) -> Result<Sizes> {
        const SCALE: f64 = 0.25;
        let sizes = self.drawn(page, SCALE, Some(HashMap::new()), 255, cancel)?.1.unwrap_or_default();
        Ok(sizes.into_iter().map(|(at, (w, h))| (at, (w / SCALE, h / SCALE))).collect())
    }

    fn drawn(&self, page: &Page, scale: f64, sizes: Option<Sizes>, paper: u8, cancel: &Cancel) -> Result<(Bitmap, Option<Sizes>)> {
        // one page takes `Limits::page_ms` at most, whoever asks
        let cancel = &cancel.within(self.limits().page_ms);
        let (w, h) = page.size();
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let (pw, ph) = ((w * scale).ceil().max(1.0), (h * scale).ceil().max(1.0));
        let lim = self.limits().raster_pixels;
        if pw > 1e6 || ph > 1e6 {
            return Err(Error::Limit("the bitmap of a page"));
        }
        let mut bm = Bitmap::new(pw as usize, ph as usize, lim)?;
        if paper != 255 {
            bm.data.chunks_exact_mut(4).for_each(|dot| dot[..3].fill(paper));
        }
        // the matrix from user space to the bitmap: where the origin and the two unit steps go
        let (o, ux, uy) = (page.to_view(0.0, 0.0), page.to_view(1.0, 0.0), page.to_view(0.0, 1.0));
        let base = Mat([(ux.0 - o.0) * scale, (ux.1 - o.1) * scale, (uy.0 - o.0) * scale, (uy.1 - o.1) * scale, o.0 * scale, o.1 * scale]);
        let mut r = R { doc: self, cancel, bm, ops_left: self.limits().operators, fonts: HashMap::new(), base, t3_depth: 0, sm_depth: 0, text_clip: vec![], layers: Arc::new(Layers::of(self)), sizes };
        let data = self.page_content(page, cancel)?;
        let res = self.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
        let gs = Gs { ctm: base, fill: [0; 3], stroke: [0; 3], fa: 1.0, sa: 1.0, width: 1.0, cap: Cap::Butt, join: Join::Miter, miter: 10.0, dash: vec![], phase: 0.0, clip: None, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, mode: 0, pat: None, tile: None, fill_cs: Cs::Gray, stroke_cs: Cs::Gray, blend: Blend::Normal, smask_from: None };
        r.run(&data, &res, gs.clone(), 0)?;
        r.annotations(page, &gs)?;
        Ok((r.bm, r.sizes))
    }
}

impl R<'_> {
    fn run(&mut self, data: &[u8], res: &Dict, start: Gs, depth: usize) -> Result<()> {
        let ops = operations(data, self.ops_left, self.doc.limits().nesting, self.cancel)?;
        self.ops_left = self.ops_left.saturating_sub(ops.len() as u64);
        let mut gs = start;
        let mut stack: Vec<Gs> = vec![];
        let mut path = Path::default();
        let mut pending_clip: Option<Rule> = None;
        let mut cur = (0.0, 0.0);
        let (mut tm, mut tlm) = (Mat::ID, Mat::ID);
        let mut n = 0u64;
        // what a layer that is not shown holds is read, for where the pen and the text go on, and paints nothing
        let (was, mut marked) = (self.bm.off, Marked::default());
        for op in &ops {
            n += 1;
            if n % 16 == 0 {
                self.cancel.check()?;
            }
            self.bm.blend = gs.blend;
            let ctm = gs.ctm;
            let pt = |x: f64, y: f64| ctm.apply(x, y);
            match op.operator.as_slice() {
                b"q" => { if stack.len() < 256 { stack.push(gs.clone()) } }
                b"Q" => { if let Some(g) = stack.pop() { gs = g } }
                b"cm" => gs.ctm = Mat([op.num(0), op.num(1), op.num(2), op.num(3), op.num(4), op.num(5)]).then(gs.ctm),
                b"w" => gs.width = op.num(0).abs(),
                b"J" => gs.cap = match op.num(0) as i32 { 1 => Cap::Round, 2 => Cap::Square, _ => Cap::Butt },
                b"j" => gs.join = match op.num(0) as i32 { 1 => Join::Round, 2 => Join::Bevel, _ => Join::Miter },
                b"M" => gs.miter = op.num(0).max(1.0),
                b"d" => {
                    gs.dash = op.operands.first().and_then(Object::as_array).map(|a| a.iter().take(64).filter_map(Object::as_f64).collect()).unwrap_or_default();
                    gs.phase = op.num(1);
                }
                b"g" => { gs.fill = gray(op.num(0)); gs.fill_cs = Cs::Gray; gs.pat = None; gs.tile = None }
                b"G" => { gs.stroke = gray(op.num(0)); gs.stroke_cs = Cs::Gray }
                b"rg" => { gs.fill = rgb(op.num(0), op.num(1), op.num(2)); gs.fill_cs = Cs::Rgb; gs.pat = None; gs.tile = None }
                b"RG" => { gs.stroke = rgb(op.num(0), op.num(1), op.num(2)); gs.stroke_cs = Cs::Rgb }
                b"k" => { gs.fill = cmyk(op.num(0), op.num(1), op.num(2), op.num(3)); gs.fill_cs = Cs::Cmyk; gs.pat = None; gs.tile = None }
                b"K" => { gs.stroke = cmyk(op.num(0), op.num(1), op.num(2), op.num(3)); gs.stroke_cs = Cs::Cmyk }
                b"cs" | b"CS" => {
                    // the space by name or from the page's resources, painted in its starting colour
                    let sp = op.operands.first().map(|o| self.cs_of(res, o, 0)).unwrap_or(Cs::Gray);
                    let c = sp.start();
                    if op.is("cs") { gs.fill = c; gs.fill_cs = sp; gs.pat = None; gs.tile = None } else { gs.stroke = c; gs.stroke_cs = sp }
                }
                b"sc" | b"scn" => {
                    let comps: Vec<f64> = op.operands.iter().filter_map(Object::as_f64).collect();
                    if let Some(Object::Name(n)) = op.operands.last() {
                        gs.pat = self.pattern(res, n);
                        gs.tile = if gs.pat.is_none() { self.tile_pattern(res, n, if comps.is_empty() { None } else { Some(by_count(op).unwrap_or([0; 3])) }) } else { None };
                    } else if !comps.is_empty() {
                        gs.fill = if comps.len() == gs.fill_cs.comps() { gs.fill_cs.colour(&comps) } else { by_count(op).unwrap_or(gs.fill) };
                        gs.pat = None; gs.tile = None;
                    }
                }
                b"SC" | b"SCN" => {
                    let comps: Vec<f64> = op.operands.iter().filter_map(Object::as_f64).collect();
                    if !comps.is_empty() && !matches!(op.operands.last(), Some(Object::Name(_))) {
                        gs.stroke = if comps.len() == gs.stroke_cs.comps() { gs.stroke_cs.colour(&comps) } else { by_count(op).unwrap_or(gs.stroke) };
                    }
                }
                b"gs" => {
                    if let Some(d) = op.operands.first().and_then(Object::as_name).and_then(|n| self.doc.dict_get(res, "ExtGState").and_then(|e| e.as_dict().and_then(|d| d.get(n).map(|o| self.doc.resolve(o))))) {
                        if let Some(d) = d.as_dict() {
                            if let Some(a) = self.doc.dict_get(d, "ca").and_then(|o| o.as_f64()) { gs.fa = a.clamp(0.0, 1.0) }
                            if let Some(a) = self.doc.dict_get(d, "CA").and_then(|o| o.as_f64()) { gs.sa = a.clamp(0.0, 1.0) }
                            if let Some(w) = self.doc.dict_get(d, "LW").and_then(|o| o.as_f64()) { gs.width = w.abs() }
                            if let Some(c) = self.doc.dict_get(d, "LC").and_then(|o| o.as_i64()) { gs.cap = match c { 1 => Cap::Round, 2 => Cap::Square, _ => Cap::Butt } }
                            if let Some(j) = self.doc.dict_get(d, "LJ").and_then(|o| o.as_i64()) { gs.join = match j { 1 => Join::Round, 2 => Join::Bevel, _ => Join::Miter } }
                            if let Some(m) = self.doc.dict_get(d, "ML").and_then(|o| o.as_f64()) { gs.miter = m.max(1.0) }
                            // the dash is an array of the array and the phase
                            if let Some(dd) = self.doc.dict_get(d, "D").and_then(|o| o.as_array().map(|a| a.to_vec())) {
                                if let Some(arr) = dd.first().map(|x| self.doc.resolve(x)).and_then(|x| x.as_array().map(|a| a.iter().take(64).filter_map(|v| self.doc.resolve(v).as_f64()).collect::<Vec<f64>>())) {
                                    gs.dash = arr;
                                    gs.phase = dd.get(1).and_then(|x| self.doc.resolve(x).as_f64()).unwrap_or(0.0);
                                }
                            }
                            if let Some(sm) = self.doc.dict_get(d, "SMask") {
                                if let Some(sd) = sm.as_dict() {
                                    let prior = gs.smask_from.take().unwrap_or_else(|| gs.clip.clone());
                                    if let Some(m) = self.soft_mask(res, sd, &gs, depth) {
                                        let mut c = prior.clone().unwrap_or_else(|| Mask::all(m.width, m.height));
                                        c.intersect(&m);
                                        gs.clip = Some(c);
                                        gs.smask_from = Some(prior);
                                    } else {
                                        gs.smask_from = Some(prior);
                                    }
                                } else if let Some(prior) = gs.smask_from.take() {
                                    // /None: back to the clip before the mask
                                    gs.clip = prior;
                                }
                            }
                            // a mode, or the first of an array of them
                            if let Some(bm) = self.doc.dict_get(d, "BM") {
                                let name = match &*bm {
                                    Object::Array(a) => a.first().map(|x| self.doc.resolve(x)),
                                    _ => Some(bm.clone()),
                                };
                                if let Some(n) = name.as_deref().and_then(Object::as_name).and_then(|n| n.as_str().map(String::from)) { gs.blend = Blend::named(&n) }
                            }
                        }
                    }
                }
                b"BT" => { tm = Mat::ID; tlm = Mat::ID; self.text_clip.clear() }
                b"ET" => {
                    // the glyphs of the clip modes become the clip
                    if !self.text_clip.is_empty() {
                        let m = Mask::from_fill(self.bm.width, self.bm.height, &self.text_clip, Rule::NonZero);
                        match gs.clip.as_mut() {
                            Some(c) => c.intersect(&m),
                            None => gs.clip = Some(m),
                        }
                        self.text_clip.clear();
                    }
                }
                b"Tf" => {
                    if let Some(n) = op.operands.first().and_then(Object::as_name) { gs.font = self.font(res, n) }
                    gs.size = op.num(1);
                }
                b"Tc" => gs.tc = op.num(0),
                b"Tw" => gs.tw = op.num(0),
                b"Tz" => gs.th = op.num(0) / 100.0,
                b"TL" => gs.tl = op.num(0),
                b"Ts" => gs.rise = op.num(0),
                b"Tr" => gs.mode = op.num(0) as i64,
                b"Td" => { tlm = Mat([1.0, 0.0, 0.0, 1.0, op.num(0), op.num(1)]).then(tlm); tm = tlm }
                b"TD" => { gs.tl = -op.num(1); tlm = Mat([1.0, 0.0, 0.0, 1.0, op.num(0), op.num(1)]).then(tlm); tm = tlm }
                b"Tm" => { tlm = Mat([op.num(0), op.num(1), op.num(2), op.num(3), op.num(4), op.num(5)]); tm = tlm }
                b"T*" => { tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -gs.tl]).then(tlm); tm = tlm }
                b"Tj" => { if let Some(Object::String(t)) = op.operands.first() { self.show(res, &gs, &mut tm, &t.bytes) } }
                b"'" => {
                    tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -gs.tl]).then(tlm);
                    tm = tlm;
                    if let Some(Object::String(t)) = op.operands.first() { self.show(res, &gs, &mut tm, &t.bytes) }
                }
                b"\"" => {
                    gs.tw = op.num(0);
                    gs.tc = op.num(1);
                    tlm = Mat([1.0, 0.0, 0.0, 1.0, 0.0, -gs.tl]).then(tlm);
                    tm = tlm;
                    if let Some(Object::String(t)) = op.operands.get(2) { self.show(res, &gs, &mut tm, &t.bytes) }
                }
                b"TJ" => {
                    if let Some(Object::Array(a)) = op.operands.first() {
                        for item in a {
                            match item {
                                Object::String(t) => self.show(res, &gs, &mut tm, &t.bytes),
                                o => {
                                    if let Some(n) = o.as_f64() {
                                        tm = Mat([1.0, 0.0, 0.0, 1.0, -n / 1000.0 * gs.size * gs.th, 0.0]).then(tm);
                                    }
                                }
                            }
                        }
                    }
                }
                b"m" => { let p = pt(op.num(0), op.num(1)); path.move_to(p); cur = p }
                b"l" => { let p = pt(op.num(0), op.num(1)); path.line_to(p); cur = p }
                b"c" => { let (a, b, p) = (pt(op.num(0), op.num(1)), pt(op.num(2), op.num(3)), pt(op.num(4), op.num(5))); path.curve_to(a, b, p); cur = p }
                b"v" => { let (b, p) = (pt(op.num(0), op.num(1)), pt(op.num(2), op.num(3))); path.curve_to(cur, b, p); cur = p }
                b"y" => { let (a, p) = (pt(op.num(0), op.num(1)), pt(op.num(2), op.num(3))); path.curve_to(a, p, p); cur = p }
                b"h" => path.close(),
                b"re" => {
                    let (x, y, w, h) = (op.num(0), op.num(1), op.num(2), op.num(3));
                    path.move_to(pt(x, y));
                    path.line_to(pt(x + w, y));
                    path.line_to(pt(x + w, y + h));
                    path.line_to(pt(x, y + h));
                    path.close();
                    cur = pt(x, y);
                }
                b"W" => pending_clip = Some(Rule::NonZero),
                b"W*" => pending_clip = Some(Rule::EvenOdd),
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                    let o = op.operator.as_slice();
                    if matches!(o, b"s" | b"b" | b"b*") { path.close() }
                    let rule = if matches!(o, b"f*" | b"B*" | b"b*") { Rule::EvenOdd } else { Rule::NonZero };
                    let subs = path.polys();
                    if matches!(o, b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*") {
                        let polys: Vec<Poly> = subs.iter().map(|s| s.0.clone()).collect();
                        if let Some(p) = gs.pat.clone() {
                            let m = Mask::from_fill(self.bm.width, self.bm.height, &polys, rule);
                            self.shade(&p.0, p.1, Some(&m), &gs);
                        } else if let Some(t) = gs.tile.clone() {
                            let m = Mask::from_fill(self.bm.width, self.bm.height, &polys, rule);
                            self.tile_fill(&t, &m, &gs);
                        } else {
                            self.bm.fill(&polys, rule, gs.fill, gs.fa, gs.clip.as_ref());
                        }
                    }
                    if matches!(o, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*") {
                        let k = gs.ctm.scale();
                        let st = Stroke { width: gs.width * k, cap: gs.cap, join: gs.join, miter_limit: gs.miter, dash: gs.dash.iter().map(|d| d * k).collect(), phase: gs.phase * k };
                        let polys = stroke(&subs, &st);
                        self.bm.fill(&polys, Rule::NonZero, gs.stroke, gs.sa, gs.clip.as_ref());
                    }
                    if let Some(rule) = pending_clip.take() {
                        let polys: Vec<Poly> = subs.iter().map(|s| s.0.clone()).collect();
                        let m = Mask::from_fill(self.bm.width, self.bm.height, &polys, rule);
                        match gs.clip.as_mut() {
                            Some(c) => c.intersect(&m),
                            None => gs.clip = Some(m),
                        }
                    }
                    path.clear();
                }
                b"sh" if self.bm.off => {}
                b"sh" => {
                    if let Some(n) = op.operands.first().and_then(Object::as_name) {
                        if let Some(sh) = self.doc.dict_get(res, "Shading").and_then(|d| d.as_dict().and_then(|d| d.get(n).map(|o| self.doc.resolve(o)))).and_then(|o| load_shading(self.doc, &o)) {
                            self.shade(&sh, gs.ctm, None, &gs);
                        }
                    }
                }
                b"BMC" => marked.begin(false),
                b"BDC" => {
                    let layer = layers::named(self.doc, res, &op.operands);
                    marked.begin(self.layers.hides(self.doc, layer.as_ref()));
                    self.bm.off = was || marked.hides();
                }
                b"EMC" => {
                    marked.end();
                    self.bm.off = was || marked.hides();
                }
                b"BI" | b"Do" if self.bm.off => {}
                b"BI" => {
                    if let (Some(Object::Dict(d)), Some(bytes)) = (op.operands.first(), op.inline.as_ref()) {
                        let st = Object::Stream(crate::object::Stream { dict: d.clone(), data: crate::object::StreamData::Owned(bytes.clone()) });
                        self.picture(&st, &gs);
                    }
                }
                b"Do" if depth < self.doc.limits().form_depth => {
                    if let Some(name) = op.operands.first().and_then(Object::as_name) {
                        self.form(res, name, &gs, depth)?;
                    }
                }
                _ => {}
            }
        }
        self.bm.off = was;
        let _ = coverage;
        Ok(())
    }

    /// Draws a picture into the unit square the matrix maps (a picture that cannot be read is left out)
    fn picture(&mut self, obj: &Object, gs: &Gs) {
        let c = gs.ctm.0;
        let most = (c[0].hypot(c[1]), c[2].hypot(c[3]));
        if let Some(sizes) = &mut self.sizes {
            if let Object::Stream(crate::object::Stream { data: crate::object::StreamData::InFile(span), .. }) = obj {
                let was = sizes.entry(span.start).or_default();
                *was = (was.0.max(most.0), was.1.max(most.1));
            }
            return;
        }
        let Ok(Some(pic)) = crate::image::load(self.doc, obj, self.cancel, 0, Some(most)) else { return };
        let det = c[0] * c[3] - c[1] * c[2];
        if det.abs() < 1e-12 || !det.is_finite() {
            return;
        }
        // device -> unit square
        let inv = move |x: f64, y: f64| {
            let (dx, dy) = (x - c[4], y - c[5]);
            ((c[3] * dx - c[2] * dy) / det, (-c[1] * dx + c[0] * dy) / det)
        };
        let corners = [gs.ctm.apply(0.0, 0.0), gs.ctm.apply(1.0, 0.0), gs.ctm.apply(1.0, 1.0), gs.ctm.apply(0.0, 1.0)];
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in corners {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        let (bx0, by0) = (x0.floor().max(0.0) as usize, y0.floor().max(0.0) as usize);
        let (bx1, by1) = ((x1.ceil().min(self.bm.width as f64)).max(0.0) as usize, (y1.ceil().min(self.bm.height as f64)).max(0.0) as usize);
        let (pw, ph) = (pic.width as f64, pic.height as f64);
        let at = |ix: i64, iy: i64| -> [f64; 4] {
            let (ix, iy) = (ix.clamp(0, pic.width as i64 - 1) as usize, iy.clamp(0, pic.height as i64 - 1) as usize);
            let o = (iy * pic.width + ix) * 4;
            [pic.rgba[o] as f64, pic.rgba[o + 1] as f64, pic.rgba[o + 2] as f64, pic.rgba[o + 3] as f64]
        };
        if self.bm.off || bx0 >= bx1 || by0 >= by1 {
            return;
        }
        // a picture that stands upright has each column's place once for all rows
        let upright = c[1] == 0.0 && c[2] == 0.0;
        // it has a sample for each dot, as `load` made it: they are taken as they are
        let fits = upright && (pw - c[0].abs()).abs() <= 1.0 && (ph - c[3].abs()).abs() <= 1.0;
        // where a dot lies between the samples of its row or column: the one before it and how far on
        let between = |at: f64, n: f64| {
            if fits {
                return ((at * n) as i64, 0.0);
            }
            let f = at * n - 0.5;
            (f.floor() as i64, f - f.floor())
        };
        let columns: Vec<Option<(i64, f64)>> = if upright {
            (bx0..bx1).map(|px| inv(px as f64 + 0.5, 0.0).0).map(|u| (0.0..1.0).contains(&u).then(|| between(u, pw))).collect()
        } else { vec![] };
        let (width, blend, clip, cancel) = (self.bm.width, self.bm.blend, gs.clip.as_ref(), self.cancel);
        let fill = [gs.fill[0] as f64, gs.fill[1] as f64, gs.fill[2] as f64];
        let plain = fits && !pic.stencil && blend == Blend::Normal && gs.fa == 1.0 && clip.is_none();
        let runs = crate::bands::runs(by1 - by0, (by1 - by0) * (bx1 - bx0));
        crate::bands::each(&mut self.bm.data[by0 * width * 4..by1 * width * 4], width * 4, runs, |run, out| {
            for (row, py) in out.chunks_exact_mut(width * 4).zip(run.start + by0..) {
                if py % 64 == 0 && cancel.stopped() {
                    return;
                }
                let v = inv(0.0, py as f64 + 0.5).1;
                if upright && !(0.0..1.0).contains(&v) {
                    continue;
                }
                let level = between(1.0 - v, ph);
                for px in bx0..bx1 {
                    let ((ix, tx), (iy, ty)) = if upright {
                        let Some(across) = columns[px - bx0] else { continue };
                        (across, level)
                    } else {
                        let (u, v) = inv(px as f64 + 0.5, py as f64 + 0.5);
                        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                            continue;
                        }
                        (between(u, pw), between(1.0 - v, ph))
                    };
                    if plain {
                        let o = (iy as usize).min(pic.height - 1) * pic.width + (ix as usize).min(pic.width - 1);
                        let s = &pic.rgba[o * 4..o * 4 + 4];
                        if s[3] == 255 {
                            row[px * 4..px * 4 + 4].copy_from_slice(s);
                            continue;
                        }
                    }
                    // bilinear between the four nearest samples
                    let (a, b, c2, d) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
                    let mix = |k: usize| (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c2[k] * (1.0 - tx) + d[k] * tx) * ty;
                    let mut k = mix(3) / 255.0 * gs.fa;
                    if let Some(m) = clip {
                        k *= m.data[py * width + px] as f64 / 255.0;
                    }
                    if k <= 0.0 {
                        continue;
                    }
                    let rgb = if pic.stencil { fill } else { [mix(0), mix(1), mix(2)] };
                    blend.put(&mut row[px * 4..px * 4 + 4], rgb, k);
                }
            }
        });
    }

    /// Paints a shading through `mask` (the shape it fills; none is everywhere) and the clip
    fn shade(&mut self, sh: &Shading, m: Mat, mask: Option<&Mask>, gs: &Gs) {
        let c = m.0;
        let det = c[0] * c[3] - c[1] * c[2];
        if det.abs() < 1e-12 || !det.is_finite() {
            return;
        }
        let (w, h) = (self.bm.width, self.bm.height);
        for py in 0..h {
            if py % 64 == 0 && self.cancel.stopped() {
                return;
            }
            for px in 0..w {
                let i = py * w + px;
                let mut k = gs.fa;
                if let Some(mk) = mask {
                    k *= mk.data[i] as f64 / 255.0;
                }
                if let Some(cl) = &gs.clip {
                    k *= cl.data[i] as f64 / 255.0;
                }
                if k <= 0.0 {
                    continue;
                }
                let (dx, dy) = (px as f64 + 0.5 - c[4], py as f64 + 0.5 - c[5]);
                let (x, y) = ((c[3] * dx - c[2] * dy) / det, (-c[1] * dx + c[0] * dy) / det);
                let Some(s) = sh.at(x, y) else { continue };
                let rgb = sh.lut[(s * 255.0 + 0.5) as usize];
                let o = i * 4;
                self.bm.put(o, [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64], k);
            }
        }
    }

    /// What the page's annotations look like (12.5.5): each one's normal appearance stream, fitted into its rectangle
    fn annotations(&mut self, page: &Page, gs: &Gs) -> Result<()> {
        let Some(list) = self.doc.dict_get(&page.dict, "Annots") else { return Ok(()) };
        let Some(list) = list.as_array() else { return Ok(()) };
        for a in list.iter().take(5000) {
            self.cancel.check()?;
            let a = self.doc.resolve(a);
            let Some(ad) = a.as_dict() else { continue };
            let flags = self.doc.dict_get(ad, "F").and_then(|o| o.as_i64()).unwrap_or(0);
            // hidden (2) and not for the screen (32); a popup is its parent's
            if flags & (2 | 32) != 0 || self.doc.dict_get(ad, "Subtype").and_then(|o| o.as_name().map(|n| n == "Popup")) == Some(true) {
                continue;
            }
            if self.layers.hides(self.doc, ad.get(&Name::new("OC"))) {
                continue;
            }
            let nums = |o: Option<Arc<Object>>| -> Option<Vec<f64>> {
                let v: Vec<f64> = o?.as_array()?.iter().take(6).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
                Some(v)
            };
            let Some(rect) = nums(self.doc.dict_get(ad, "Rect")).filter(|r| r.len() == 4 && r.iter().all(|x| x.is_finite())) else { continue };
            let Some(ap) = self.doc.dict_get(ad, "AP") else { continue };
            let Some(n) = ap.as_dict().and_then(|d| self.doc.dict_get(d, "N")) else { continue };
            // a stream, or states of one: the one /AS names
            let form = match &*n {
                Object::Stream(_) => n.clone(),
                Object::Dict(states) => {
                    let Some(state) = self.doc.dict_get(ad, "AS").and_then(|o| o.as_name().cloned()) else { continue };
                    let Some(f) = states.get(&state) else { continue };
                    self.doc.resolve(f)
                }
                _ => continue,
            };
            let Object::Stream(st) = &*form else { continue };
            let bbox = nums(self.doc.dict_get(&st.dict, "BBox")).filter(|b| b.len() == 4).unwrap_or_else(|| vec![0.0, 0.0, 1.0, 1.0]);
            let m = nums(self.doc.dict_get(&st.dict, "Matrix")).filter(|m| m.len() == 6).map(|v| Mat([v[0], v[1], v[2], v[3], v[4], v[5]])).unwrap_or(Mat::ID);
            // the box of the form's corners through its matrix, fitted into the rectangle (algorithm 8.1)
            let corners = [m.apply(bbox[0], bbox[1]), m.apply(bbox[2], bbox[1]), m.apply(bbox[2], bbox[3]), m.apply(bbox[0], bbox[3])];
            let (x0, x1) = (corners.iter().map(|c| c.0).fold(f64::MAX, f64::min), corners.iter().map(|c| c.0).fold(f64::MIN, f64::max));
            let (y0, y1) = (corners.iter().map(|c| c.1).fold(f64::MAX, f64::min), corners.iter().map(|c| c.1).fold(f64::MIN, f64::max));
            let (rx0, rx1, ry0, ry1) = (rect[0].min(rect[2]), rect[0].max(rect[2]), rect[1].min(rect[3]), rect[1].max(rect[3]));
            let sx = if x1 - x0 > 1e-9 { (rx1 - rx0) / (x1 - x0) } else { 1.0 };
            let sy = if y1 - y0 > 1e-9 { (ry1 - ry0) / (y1 - y0) } else { 1.0 };
            let fit = Mat([sx, 0.0, 0.0, sy, rx0 - x0 * sx, ry0 - y0 * sy]);
            let mut g = gs.clone();
            g.ctm = fit.then(self.base);
            let res = self.doc.dict_get(&page.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
            // one that fails ends within what it was drawing
            let _ = self.form_obj(&res, &form, &g, 0);
            self.bm.off = false;
        }
        Ok(())
    }

    /// The colour space a `cs` names or an array gives (8.6.3 to 8.6.8)
    fn cs_of(&self, res: &Dict, o: &Object, depth: usize) -> Cs {
        if depth > 4 {
            return Cs::Gray;
        }
        let o = self.doc.resolve(o);
        match &*o {
            Object::Name(n) => match n.as_str().unwrap_or("") {
                "DeviceGray" | "G" | "CalGray" => Cs::Gray,
                "DeviceRGB" | "RGB" | "CalRGB" => Cs::Rgb,
                "DeviceCMYK" | "CMYK" => Cs::Cmyk,
                "Pattern" => Cs::Pattern,
                other => match self.doc.dict_get(res, "ColorSpace").and_then(|d| d.as_dict().and_then(|d| d.get(&Name::new(other)).cloned())) {
                    Some(e) => self.cs_of(res, &e, depth + 1),
                    None => Cs::Gray,
                },
            },
            Object::Array(a) => {
                let kind = a.first().map(|x| self.doc.resolve(x)).and_then(|x| x.as_name().and_then(|n| n.as_str().map(String::from))).unwrap_or_default();
                let at = |i: usize| a.get(i).cloned();
                match kind.as_str() {
                    "CalGray" => Cs::Gray,
                    "CalRGB" => Cs::Rgb,
                    "Lab" => Cs::Lab,
                    "ICCBased" => {
                        let n = at(1).map(|x| self.doc.resolve(&x)).and_then(|x| match &*x { Object::Stream(s) => self.doc.dict_get(&s.dict, "N").and_then(|n| n.as_i64()), _ => None }).unwrap_or(3);
                        match n { 1 => Cs::Gray, 4 => Cs::Cmyk, _ => Cs::Rgb }
                    }
                    "Separation" | "DeviceN" => {
                        let n = if kind == "Separation" { 1 } else { at(1).map(|x| self.doc.resolve(&x)).and_then(|x| x.as_array().map(|v| v.len())).unwrap_or(1) };
                        let alt = at(2).map(|x| self.cs_of(res, &x, depth + 1)).unwrap_or(Cs::Gray);
                        let f = at(3).and_then(|x| Function::load(self.doc, &x, 0)).map(Arc::new);
                        Cs::Tint(Box::new(alt), f, n.max(1))
                    }
                    "Indexed" | "I" => {
                        let base = at(1).map(|x| self.cs_of(res, &x, depth + 1)).unwrap_or(Cs::Rgb);
                        let table = at(3).map(|x| self.doc.resolve(&x)).and_then(|x| match &*x {
                            Object::String(s) => Some(s.bytes.clone()),
                            Object::Stream(_) => self.doc.stream_data(&x, self.cancel).ok(),
                            _ => None,
                        }).unwrap_or_default();
                        if table.len() < base.comps().max(1) { Cs::Gray } else { Cs::Indexed(Box::new(base), Arc::new(table)) }
                    }
                    "Pattern" => Cs::Pattern,
                    _ => Cs::Gray,
                }
            }
            _ => Cs::Gray,
        }
    }

    fn pattern(&self, res: &Dict, name: &Name) -> Option<Arc<(Shading, Mat)>> {
        let p = self.doc.dict_get(res, "Pattern")?;
        let entry = p.as_dict()?.get(name)?;
        let obj = self.doc.resolve(entry);
        let d = match &*obj {
            Object::Dict(d) => d.clone(),
            Object::Stream(s) => s.dict.clone(),
            _ => return None,
        };
        if self.doc.dict_get(&d, "PatternType")?.as_i64()? != 2 {
            return None;
        }
        let sh = load_shading(self.doc, &*self.doc.dict_get(&d, "Shading")?)?;
        let m = self.doc.dict_get(&d, "Matrix").and_then(|m| {
            let v: Vec<f64> = m.as_array()?.iter().take(6).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
            (v.len() == 6).then(|| Mat([v[0], v[1], v[2], v[3], v[4], v[5]]))
        });
        Some(Arc::new((sh, m.unwrap_or(Mat::ID).then(self.base))))
    }

    fn tile_pattern(&self, res: &Dict, name: &Name, colour: Option<[u8; 3]>) -> Option<Arc<Tile>> {
        let p = self.doc.dict_get(res, "Pattern")?;
        let obj = self.doc.resolve(p.as_dict()?.get(name)?);
        let Object::Stream(s) = &*obj else { return None };
        if self.doc.dict_get(&s.dict, "PatternType")?.as_i64()? != 1 {
            return None;
        }
        let nums = |k: &str, n: usize| -> Option<Vec<f64>> {
            let v: Vec<f64> = self.doc.dict_get(&s.dict, k)?.as_array()?.iter().take(n).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
            (v.len() == n && v.iter().all(|x| x.is_finite())).then_some(v)
        };
        let b = nums("BBox", 4)?;
        let xs = self.doc.dict_get(&s.dict, "XStep").and_then(|o| o.as_f64()).filter(|x| x.is_finite() && *x != 0.0).unwrap_or(b[2] - b[0]);
        let ys = self.doc.dict_get(&s.dict, "YStep").and_then(|o| o.as_f64()).filter(|x| x.is_finite() && *x != 0.0).unwrap_or(b[3] - b[1]);
        if xs == 0.0 || ys == 0.0 {
            return None;
        }
        let m = nums("Matrix", 6).map(|v| Mat([v[0], v[1], v[2], v[3], v[4], v[5]])).unwrap_or(Mat::ID);
        let uncoloured = self.doc.dict_get(&s.dict, "PaintType").and_then(|o| o.as_i64()) == Some(2);
        Some(Arc::new(Tile { obj: (*obj).clone(), matrix: m.then(self.base), bbox: [b[0].min(b[2]), b[1].min(b[3]), b[0].max(b[2]), b[1].max(b[3])], step: (xs.abs(), ys.abs()), colour: if uncoloured { colour.or(Some([0; 3])) } else { None } }))
    }

    /// Paints a tiling pattern through the shape `mask` and the clip: the cell drawn at each step that touches it
    fn tile_fill(&mut self, t: &Tile, mask: &Mask, gs: &Gs) {
        let Object::Stream(s) = &t.obj else { return };
        if self.t3_depth >= 3 {
            return;
        }
        // the device box of the shape, then its pattern-space box
        let (w, h) = (mask.width, mask.height);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            let row = &mask.data[y * w..(y + 1) * w];
            if let (Some(a), Some(b)) = (row.iter().position(|v| *v > 0), row.iter().rposition(|v| *v > 0)) {
                x0 = x0.min(a);
                x1 = x1.max(b + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
            }
        }
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let c = t.matrix.0;
        let det = c[0] * c[3] - c[1] * c[2];
        if det.abs() < 1e-12 || !det.is_finite() {
            return;
        }
        let inv = |x: f64, y: f64| {
            let (dx, dy) = (x - c[4], y - c[5]);
            ((c[3] * dx - c[2] * dy) / det, (-c[1] * dx + c[0] * dy) / det)
        };
        let corners = [inv(x0 as f64, y0 as f64), inv(x1 as f64, y0 as f64), inv(x1 as f64, y1 as f64), inv(x0 as f64, y1 as f64)];
        let (px0, px1) = (corners.iter().map(|p| p.0).fold(f64::MAX, f64::min), corners.iter().map(|p| p.0).fold(f64::MIN, f64::max));
        let (py0, py1) = (corners.iter().map(|p| p.1).fold(f64::MAX, f64::min), corners.iter().map(|p| p.1).fold(f64::MIN, f64::max));
        let (i0, i1) = (((px0 - t.bbox[2]) / t.step.0).floor() as i64, ((px1 - t.bbox[0]) / t.step.0).ceil() as i64);
        let (j0, j1) = (((py0 - t.bbox[3]) / t.step.1).floor() as i64, ((py1 - t.bbox[1]) / t.step.1).ceil() as i64);
        if (i1 - i0).saturating_mul(j1 - j0) > 4096 || i1 < i0 || j1 < j0 {
            return;
        }
        let own = self.doc.dict_get(&s.dict, "Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_default();
        let Ok(data) = self.doc.stream_data(&t.obj, self.cancel) else { return };
        let mut shape = mask.clone();
        if let Some(cl) = &gs.clip {
            shape.intersect(cl);
        }
        for j in j0..=j1 {
            for i in i0..=i1 {
                if self.cancel.stopped() {
                    return;
                }
                let m = Mat([1.0, 0.0, 0.0, 1.0, i as f64 * t.step.0, j as f64 * t.step.1]).then(t.matrix);
                let poly: Poly = vec![m.apply(t.bbox[0], t.bbox[1]), m.apply(t.bbox[2], t.bbox[1]), m.apply(t.bbox[2], t.bbox[3]), m.apply(t.bbox[0], t.bbox[3])];
                let mut cell = Mask::from_fill(w, h, &[poly], Rule::NonZero);
                cell.intersect(&shape);
                let mut g = gs.clone();
                g.ctm = m;
                g.clip = Some(cell);
                g.pat = None;
                g.tile = None;
                g.smask_from = None;
                if let Some(col) = t.colour {
                    g.fill = col;
                    g.stroke = col;
                }
                self.t3_depth += 1;
                let _ = self.run(&data, &own, g, 1);
                self.t3_depth -= 1;
            }
        }
    }

    fn font(&mut self, res: &Dict, name: &Name) -> Option<Arc<Font>> {
        let fonts = self.doc.dict_get(res, "Font")?;
        let entry = fonts.as_dict()?.get(name)?;
        if let Object::Ref(r) = entry {
            if let Some(f) = self.fonts.get(r) {
                return Some(f.clone());
            }
        }
        let f = self.doc.font(entry, self.cancel)?;
        if let Object::Ref(r) = entry {
            if self.fonts.len() < 1024 {
                self.fonts.insert(*r, f.clone());
            }
        }
        Some(f)
    }

    /// Shows a string: each glyph drawn where the text matrix has it, then the matrix moved on
    fn show(&mut self, res: &Dict, gs: &Gs, tm: &mut Mat, s: &[u8]) {
        let Some(font) = gs.font.clone() else { return };
        for g in font.glyphs(s) {
            let w = g.width / 1000.0;
            if let Some(t3) = &font.type3 {
                if matches!(gs.mode, 0..=2) && self.t3_depth < 3 && !self.cancel.stopped() {
                    let proc = font.glyph_name(g.code as u8).and_then(|n| self.doc.dict_get(&t3.procs, &n));
                    if let Some(data) = proc.and_then(|p| self.doc.stream_data(&p, self.cancel).ok()) {
                        let mut g2 = gs.clone();
                        g2.ctm = Mat(t3.matrix).then(Mat([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise])).then(*tm).then(gs.ctm);
                        g2.font = None;
                        g2.mode = 0;
                        let res2 = t3.resources.clone().unwrap_or_else(|| res.clone());
                        self.t3_depth += 1;
                        let _ = self.run(&data, &res2, g2, 1);
                        self.t3_depth -= 1;
                    }
                }
                let tx = w * gs.size * gs.th + (gs.tc + if g.space { gs.tw } else { 0.0 }) * gs.th;
                *tm = Mat([1.0, 0.0, 0.0, 1.0, tx, 0.0]).then(*tm);
                continue;
            }
            // modes 0 to 2 paint, 3 is invisible, and 4 to 7 do the same and add the glyphs to the clip at the end of the text object
            if (0..=7).contains(&gs.mode) {
                // a font with no stand-in (Symbol, Zapf Dingbats) leaves its place: a thin box as wide as the glyph
                if matches!(font.face, crate::font::Face::Nothing) && !g.space && g.width > 0.0 && !g.text.trim().is_empty() {
                    let m = Mat([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]).then(*tm).then(gs.ctm);
                    let mut p = Path::default();
                    let (x0, x1) = (w * 0.1, w * 0.9);
                    p.move_to(m.apply(x0, 0.0));
                    p.line_to(m.apply(x1, 0.0));
                    p.line_to(m.apply(x1, 0.7));
                    p.line_to(m.apply(x0, 0.7));
                    p.close();
                    let st = Stroke { width: 0.6, cap: Cap::Butt, join: Join::Miter, miter_limit: 10.0, dash: vec![], phase: 0.0 };
                    self.bm.fill(&stroke(&p.polys(), &st), Rule::NonZero, gs.fill, gs.fa * 0.5, gs.clip.as_ref());
                }
                if let Some(cmds) = font.drawn.get(g.code, || outline(&font, &g).map(Arc::new)) {
                    let m = Mat([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]).then(*tm).then(gs.ctm);
                    let mut p = Path::default();
                    for c in cmds.iter().copied() {
                        match c {
                            Cmd::Move(x, y) => p.move_to(m.apply(x, y)),
                            Cmd::Line(x, y) => p.line_to(m.apply(x, y)),
                            Cmd::Quad(x1, y1, x, y) => {
                                // a quadratic as the cubic with the same curve
                                let a = p.last().unwrap_or(m.apply(x1, y1));
                                let q = m.apply(x1, y1);
                                let e = m.apply(x, y);
                                p.curve_to((a.0 + 2.0 / 3.0 * (q.0 - a.0), a.1 + 2.0 / 3.0 * (q.1 - a.1)), (e.0 + 2.0 / 3.0 * (q.0 - e.0), e.1 + 2.0 / 3.0 * (q.1 - e.1)), e);
                            }
                            Cmd::Cubic(x1, y1, x2, y2, x, y) => p.curve_to(m.apply(x1, y1), m.apply(x2, y2), m.apply(x, y)),
                            Cmd::Close => p.close(),
                        }
                    }
                    let subs = p.polys();
                    let polys: Vec<Poly> = subs.iter().map(|s| s.0.clone()).collect();
                    if gs.mode >= 4 && self.text_clip.len() < 1 << 20 {
                        self.text_clip.extend(polys.iter().cloned());
                    }
                    if matches!(gs.mode & 3, 0 | 2) {
                        self.bm.fill(&polys, Rule::NonZero, gs.fill, gs.fa, gs.clip.as_ref());
                    }
                    if matches!(gs.mode & 3, 1 | 2) {
                        let k = gs.ctm.scale();
                        let st = Stroke { width: gs.width * k, cap: gs.cap, join: gs.join, miter_limit: gs.miter, dash: vec![], phase: 0.0 };
                        self.bm.fill(&stroke(&subs, &st), Rule::NonZero, gs.stroke, gs.sa, gs.clip.as_ref());
                    }
                }
            }
            let tx = w * gs.size * gs.th + (gs.tc + if g.space { gs.tw } else { 0.0 }) * gs.th;
            *tm = Mat([1.0, 0.0, 0.0, 1.0, tx, 0.0]).then(*tm);
        }
    }

    fn form(&mut self, res: &Dict, name: &Name, gs: &Gs, depth: usize) -> Result<()> {
        let Some(xo) = self.doc.dict_get(res, "XObject") else { return Ok(()) };
        let Some(entry) = xo.as_dict().and_then(|d| d.get(name)) else { return Ok(()) };
        let obj = self.doc.resolve(entry);
        self.form_obj(res, &obj, gs, depth)
    }

    fn form_obj(&mut self, res: &Dict, obj: &Object, gs: &Gs, depth: usize) -> Result<()> {
        let Object::Stream(s) = obj else { return Ok(()) };
        if self.layers.hides(self.doc, s.dict.get(&Name::new("OC"))) {
            return Ok(());
        }
        if self.doc.dict_get(&s.dict, "Subtype").and_then(|o| o.as_name().map(|n| n == "Image")) == Some(true) {
            self.picture(obj, gs);
            return Ok(());
        }
        if self.doc.dict_get(&s.dict, "Subtype").and_then(|o| o.as_name().map(|n| n == "Form")) != Some(true) {
            return Ok(());
        }
        let mut inner = gs.clone();
        if let Some(m) = self.doc.dict_get(&s.dict, "Matrix").and_then(|m| {
            let v: Vec<f64> = m.as_array()?.iter().take(6).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
            (v.len() == 6).then(|| Mat([v[0], v[1], v[2], v[3], v[4], v[5]]))
        }) {
            inner.ctm = m.then(inner.ctm);
        }
        // the form's bounding box clips it
        if let Some(b) = self.doc.dict_get(&s.dict, "BBox").and_then(|b| {
            let v: Vec<f64> = b.as_array()?.iter().take(4).filter_map(|x| self.doc.resolve(x).as_f64()).collect();
            (v.len() == 4).then_some(v)
        }) {
            let c = inner.ctm;
            let poly: Poly = vec![c.apply(b[0], b[1]), c.apply(b[2], b[1]), c.apply(b[2], b[3]), c.apply(b[0], b[3])];
            let m = Mask::from_fill(self.bm.width, self.bm.height, &[poly], Rule::NonZero);
            match inner.clip.as_mut() {
                Some(c) => c.intersect(&m),
                None => inner.clip = Some(m),
            }
        }
        let own = self.doc.dict_get(&s.dict, "Resources").and_then(|r| r.as_dict().cloned());
        let Ok(data) = self.doc.stream_data(obj, self.cancel) else { return Ok(()) };
        self.run(&data, own.as_ref().unwrap_or(res), inner, depth + 1)
    }

    /// The mask an ExtGState soft mask makes: its group drawn on black (luminosity) or on black and white (alpha)
    fn soft_mask(&mut self, res: &Dict, d: &Dict, gs: &Gs, depth: usize) -> Option<Mask> {
        if self.sm_depth >= 2 {
            return None;
        }
        let group = self.doc.dict_get(d, "G")?;
        let luminosity = self.doc.dict_get(d, "S").and_then(|o| o.as_name().map(|n| n == "Luminosity")).unwrap_or(false);
        let (w, h) = (self.bm.width, self.bm.height);
        let lim = self.doc.limits().raster_pixels;
        let draw = |me: &mut Self, backdrop: u8| -> Option<Vec<u8>> {
            let mut bm = Bitmap::new(w, h, lim).ok()?;
            for px in bm.data.chunks_mut(4) {
                px[..3].fill(backdrop);
            }
            let mut sub = R { doc: me.doc, cancel: me.cancel, bm, ops_left: me.ops_left, fonts: HashMap::new(), base: me.base, t3_depth: me.t3_depth, sm_depth: me.sm_depth + 1, text_clip: vec![], layers: me.layers.clone(), sizes: me.sizes.take() };
            let mut g = gs.clone();
            g.clip = None;
            g.smask_from = None;
            g.fa = 1.0;
            g.sa = 1.0;
            g.blend = Blend::Normal;
            g.fill = [0; 3];
            g.stroke = [0; 3];
            let _ = sub.form_obj(res, &group, &g, depth);
            me.ops_left = sub.ops_left;
            me.sizes = sub.sizes;
            Some(sub.bm.data)
        };
        let black = draw(self, 0)?;
        let mut data = vec![0u8; w * h];
        if luminosity {
            for (i, px) in black.chunks(4).enumerate() {
                data[i] = ((px[0] as u32 * 77 + px[1] as u32 * 151 + px[2] as u32 * 28) >> 8) as u8;
            }
        } else {
            let white = draw(self, 255)?;
            for (i, (b, wt)) in black.chunks(4).zip(white.chunks(4)).enumerate() {
                let diff = (0..3).map(|k| wt[k].saturating_sub(b[k]) as u32).max().unwrap_or(0);
                data[i] = 255 - diff.min(255) as u8;
            }
        }
        Some(Mask { width: w, height: h, data })
    }
}
