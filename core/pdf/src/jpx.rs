//! JPEG 2000 pictures (`JPXDecode`, 7.4.9): ITU-T T.800, the bare codestream or the JP2 file around it.
//! Not read: packet headers kept apart from their packets (PPM, PPT), and more than 16 bits a sample.
//! One that is shown small is read only as far as it is needed: every level left out is a quarter of the work.
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::mq::{Cx, Mq};

const BAD: Error = Error::Unsupported("a JPEG 2000 picture that is damaged or of a rare kind");
// precincts, and blocks of a picture, that are looked after at most
const PARTS: usize = 4_000_000;

/// The colours the file itself names
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colours {
    Gray,
    Rgb,
    Ycc,
    Cmyk,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub depth: u32,
    pub px: Vec<u16>,
}

/// Every plane is of the picture's size
#[derive(Clone, Debug, PartialEq)]
pub struct Jpx {
    pub w: usize,
    pub h: usize,
    /// the colours, in their order
    pub planes: Vec<Plane>,
    pub alpha: Option<Plane>,
    pub colours: Option<Colours>,
    pub damaged: bool,
}

fn be(b: &[u8], at: usize, n: usize) -> Result<usize> {
    Ok(b.get(at..at + n).ok_or(BAD)?.iter().fold(0, |v, x| v << 8 | usize::from(*x)))
}

// ---- what the markers say (annex A)

#[derive(Clone, Debug)]
struct Coding {
    levels: usize,
    // the exponents of a block's sides
    block: (u32, u32),
    style: u8,
    exact: bool,
    precincts: Vec<(u32, u32)>,
}

impl Coding {
    fn read(b: &[u8], own: bool) -> Result<Coding> {
        let levels = be(b, 0, 1)?;
        let block = (be(b, 1, 1)? as u32 + 2, be(b, 2, 1)? as u32 + 2);
        if levels > 32 || block.0 > 10 || block.1 > 10 || block.0 + block.1 > 12 {
            return Err(BAD);
        }
        let precincts = (0..=levels).map(|r| if own { be(b, 5 + r, 1).map(|p| (p as u32 & 15, p as u32 >> 4)) } else { Ok((15, 15)) }).collect::<Result<Vec<_>>>()?;
        if precincts.iter().skip(1).any(|p| p.0 == 0 || p.1 == 0) {
            return Err(BAD);
        }
        Ok(Coding { levels, block, style: be(b, 3, 1)? as u8, exact: be(b, 4, 1)? == 1, precincts })
    }
}

#[derive(Clone, Debug)]
struct Steps {
    guard: u32,
    derived: bool,
    // exponent and mantissa of each band
    of: Vec<(u32, u32)>,
}

impl Steps {
    fn read(b: &[u8]) -> Result<Steps> {
        let s = be(b, 0, 1)?;
        let of = match s & 31 {
            0 => b[1..].iter().map(|v| (u32::from(*v) >> 3, 0)).collect(),
            1 | 2 => b[1..].chunks_exact(2).map(|v| (u32::from(v[0]) >> 3, (u32::from(v[0]) & 7) << 8 | u32::from(v[1]))).collect(),
            _ => return Err(BAD),
        };
        Ok(Steps { guard: s as u32 >> 5, derived: s & 31 == 1, of })
    }
    fn band(&self, i: usize) -> Result<(u32, u32)> {
        if self.derived {
            let (e, m) = *self.of.first().ok_or(BAD)?;
            return Ok((e.saturating_sub((i.saturating_sub(1) / 3) as u32), m));
        }
        self.of.get(i).copied().ok_or(BAD)
    }
}

/// How one tile, or every one, is written
#[derive(Clone, Debug)]
struct How {
    order: u8,
    layers: usize,
    mixed: bool,
    coding: Vec<Option<Coding>>,
    steps: Vec<Option<Steps>>,
    // whether a component's own said it: that goes before what is said for all
    own: Vec<(bool, bool)>,
    shift: Vec<u32>,
    turns: Vec<Turn>,
}

// one stretch of the order the packets come in
#[derive(Clone, Copy, Debug)]
struct Turn {
    levels: (usize, usize),
    parts: (usize, usize),
    layers: usize,
    order: u8,
}

impl How {
    fn marker(&mut self, kind: u8, b: &[u8]) -> Result<()> {
        let n = self.coding.len();
        let wide = if n < 257 { 1 } else { 2 };
        let own = |b: &[u8]| be(b, 0, wide).and_then(|c| if c < n { Ok(c) } else { Err(BAD) });
        match kind {
            0x52 => {
                let s = be(b, 0, 1)?;
                (self.order, self.layers, self.mixed) = (be(b, 1, 1)? as u8, be(b, 2, 2)?, be(b, 4, 1)? == 1);
                let c = Coding::read(&b[5..], s & 1 == 1)?;
                for i in (0..n).filter(|i| !self.own[*i].0) {
                    self.coding[i] = Some(c.clone());
                }
            }
            0x53 => {
                let c = own(b)?;
                self.coding[c] = Some(Coding::read(b.get(wide + 1..).ok_or(BAD)?, be(b, wide, 1)? & 1 == 1)?);
                self.own[c].0 = true;
            }
            0x5c => {
                let s = Steps::read(b)?;
                for i in (0..n).filter(|i| !self.own[*i].1) {
                    self.steps[i] = Some(s.clone());
                }
            }
            0x5d => {
                let c = own(b)?;
                self.steps[c] = Some(Steps::read(b.get(wide..).ok_or(BAD)?)?);
                self.own[c].1 = true;
            }
            0x5e => self.shift[own(b)?] = be(b, wide + 1, 1)? as u32,
            0x5f => {
                for t in b.chunks_exact(5 + 2 * wide) {
                    let last = be(t, 4 + wide, wide)?;
                    self.turns.push(Turn {
                        levels: (be(t, 0, 1)?, be(t, 3 + wide, 1)?), parts: (be(t, 1, wide)?, if last == 0 { n } else { last.min(n) }),
                        layers: be(t, 1 + wide, 2)?, order: be(t, 4 + 2 * wide, 1)? as u8,
                    });
                }
            }
            0x60 | 0x61 => return Err(BAD),
            _ => {}
        }
        Ok(())
    }
}

struct Part {
    depth: u32,
    dx: usize,
    dy: usize,
}

struct Tile<'a> {
    how: Option<How>,
    data: Vec<&'a [u8]>,
}

// ---- the places of things (annex B)

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Area {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Area {
    fn w(&self) -> usize {
        self.x1.saturating_sub(self.x0)
    }
    fn h(&self) -> usize {
        self.y1.saturating_sub(self.y0)
    }
    fn each(&self, f: impl Fn(usize, bool) -> usize) -> Area {
        Area { x0: f(self.x0, true), y0: f(self.y0, false), x1: f(self.x1, true), y1: f(self.y1, false) }
    }
}

fn shr_up(v: usize, n: usize) -> usize {
    if n >= 40 { usize::from(v > 0) } else { v.div_ceil(1 << n) }
}

/// Numbers told from coarse to fine (B.10.2)
struct Tree {
    // how wide each level is and where it begins, the finest first
    levels: Vec<(usize, usize)>,
    nodes: Vec<(u32, u32)>,
}

impl Tree {
    fn new(w: usize, h: usize) -> Tree {
        let (mut levels, mut n, mut w, mut h) = (vec![], 0, w, h);
        while w * h > 0 {
            levels.push((w, n));
            n += w * h;
            if w * h == 1 {
                break;
            }
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
        }
        Tree { levels, nodes: vec![(u32::MAX, 0); n] }
    }
    // whether the number at `x`, `y` is under `most`
    fn under(&mut self, x: usize, y: usize, most: u32, b: &mut Heads) -> Result<bool> {
        let mut low = 0;
        for (l, (w, from)) in self.levels.iter().enumerate().rev() {
            let node = &mut self.nodes[from + (y >> l) * w + (x >> l)];
            low = low.max(node.1);
            while low < most && low < node.0 {
                if b.bit()? == 1 { node.0 = low } else { low += 1 }
            }
            node.1 = low;
        }
        let (w, _) = self.levels[0];
        Ok(self.nodes[y * w + x].0 < most)
    }
    fn number(&self, x: usize, y: usize) -> u32 {
        self.nodes[y * self.levels[0].0 + x].0
    }
}

/// The bits of packet heads: after a byte of ones comes one of seven bits
struct Heads<'a> {
    data: &'a [u8],
    at: usize,
    left: u32,
}

impl Heads<'_> {
    fn bit(&mut self) -> Result<u32> {
        if self.left == 0 {
            self.data.get(self.at).ok_or(BAD)?;
            self.left = if self.at > 0 && self.data[self.at - 1] == 0xff { 7 } else { 8 };
            self.at += 1;
        }
        self.left -= 1;
        Ok(u32::from(self.data[self.at - 1]) >> self.left & 1)
    }
    fn bits(&mut self, n: u32) -> Result<u32> {
        (0..n).try_fold(0, |v, _| Ok(v << 1 | self.bit()?))
    }
    // a bit of a pass that is not coded: ones at its end are left out
    fn raw(&mut self) -> bool {
        self.bit().unwrap_or(1) == 1
    }
}

// the bytes of passes that were closed together: how many passes there are, and may be
struct Run<'a> {
    passes: usize,
    most: usize,
    data: Vec<&'a [u8]>,
}

struct Block<'a> {
    // in the band's own places
    at: Area,
    // planes of nothing at the top; none: it did not come yet
    empty: Option<u32>,
    long: u32,
    runs: Vec<Run<'a>>,
}

struct Precinct<'a> {
    // for each band: how many blocks across, their trees, and which blocks
    bands: Vec<(usize, Tree, Tree, Vec<Block<'a>>)>,
    // where it lies on the picture's grid
    at: (usize, usize),
    layers: usize,
}

struct Band {
    at: Area,
    // 0 the small picture itself, 1 across, 2 down, 3 both
    kind: usize,
    planes: u32,
    step: f32,
}

struct Level<'a> {
    at: Area,
    bands: Vec<Band>,
    precincts: Vec<Precinct<'a>>,
}

fn levels<'a>(tile: Area, part: &Part, c: &Coding, s: &Steps, shift: u32, room: &mut usize) -> Result<Vec<Level<'a>>> {
    let own = tile.each(|v, x| v.div_ceil(if x { part.dx } else { part.dy }));
    let mut out = vec![];
    for r in 0..=c.levels {
        let down = c.levels - r;
        let at = own.each(|v, _| shr_up(v, down));
        let kinds: &[usize] = if r == 0 { &[0] } else { &[1, 2, 3] };
        let n = if r == 0 { down } else { down + 1 };
        let mut bands = vec![];
        for kind in kinds {
            let area = own.each(|v, x| {
                let odd = if x { kind & 1 } else { kind >> 1 };
                if odd == 0 || n > 40 { shr_up(v, n) } else { shr_up(v.saturating_sub(1 << (n - 1)), n) }
            });
            let (e, m) = s.band(if r == 0 { 0 } else { 3 * (r - 1) + kind })?;
            let gain = [0, 1, 1, 2][*kind];
            let step = if c.exact { 1.0 } else { (1.0 + m as f32 / 2048.0) * 2f32.powi((part.depth + gain) as i32 - e as i32) };
            bands.push(Band { at: area, kind: *kind, planes: (s.guard + e + shift).saturating_sub(1), step });
        }
        // precincts, and the blocks of each
        let (px, py) = c.precincts[r];
        let mut precincts = vec![];
        if at.w() > 0 && at.h() > 0 {
            let (x0, y0, x1, y1) = (at.x0 >> px, at.y0 >> py, shr_up(at.x1, px as usize), shr_up(at.y1, py as usize));
            *room = (x1 - x0).checked_mul(y1 - y0).and_then(|n| room.checked_sub(n)).ok_or(Error::Limit("the size of a picture"))?;
            // in a band a precinct has half the sides
            let half = u32::from(r > 0);
            let (bx, by) = (px - half, py - half);
            let (cx, cy) = (c.block.0.min(bx), c.block.1.min(by));
            for j in y0..y1 {
                for i in x0..x1 {
                    let mut of = vec![];
                    for b in &bands {
                        let a = Area { x0: (i << bx).max(b.at.x0), y0: (j << by).max(b.at.y0), x1: ((i + 1) << bx).min(b.at.x1), y1: ((j + 1) << by).min(b.at.y1) };
                        if a.w() == 0 || a.h() == 0 {
                            of.push((0, Tree::new(0, 0), Tree::new(0, 0), vec![]));
                            continue;
                        }
                        let (u0, v0, u1, v1) = (a.x0 >> cx, a.y0 >> cy, shr_up(a.x1, cx as usize), shr_up(a.y1, cy as usize));
                        *room = (u1 - u0).checked_mul(v1 - v0).and_then(|n| room.checked_sub(n)).ok_or(Error::Limit("the size of a picture"))?;
                        let blocks = (v0..v1).flat_map(|v| (u0..u1).map(move |u| (u, v))).map(|(u, v)| Block {
                            at: Area { x0: (u << cx).max(a.x0), y0: (v << cy).max(a.y0), x1: ((u + 1) << cx).min(a.x1), y1: ((v + 1) << cy).min(a.y1) },
                            empty: None, long: 3, runs: vec![],
                        }).collect();
                        of.push((u1 - u0, Tree::new(u1 - u0, v1 - v0), Tree::new(u1 - u0, v1 - v0), blocks));
                    }
                    let place = ((i << px << down) * part.dx, (j << py << down) * part.dy);
                    precincts.push(Precinct { bands: of, at: (place.0.max(tile.x0), place.1.max(tile.y0)), layers: 0 });
                }
            }
        }
        out.push(Level { at, bands, precincts });
    }
    Ok(out)
}

// which run gets how many bytes
type Lens = Vec<(usize, usize)>;

// one packet: what a layer adds to a precinct (B.10)
fn packet<'a>(data: &'a [u8], p: &mut Precinct<'a>, layer: usize, bands: &[Band], style: u8) -> Result<&'a [u8]> {
    let data = if data.starts_with(&[0xff, 0x91]) { data.get(6..).ok_or(BAD)? } else { data };
    let mut b = Heads { data, at: 0, left: 0 };
    // which blocks, and how many bytes each has more
    let mut came: Vec<(usize, usize, Lens)> = vec![];
    if b.bit()? == 1 {
        for (i, (w, here, empty, blocks)) in p.bands.iter_mut().enumerate() {
            for (k, block) in blocks.iter_mut().enumerate() {
                let (x, y) = (k % *w, k / *w);
                let first = block.empty.is_none();
                if !(if first { here.under(x, y, layer as u32 + 1, &mut b)? } else { b.bit()? == 1 }) {
                    continue;
                }
                if first {
                    let mut n = 1;
                    while !empty.under(x, y, n, &mut b)? {
                        n += 1;
                        if n > bands[i].planes + 1 {
                            return Err(BAD);
                        }
                    }
                    block.empty = Some(empty.number(x, y));
                }
                let mut passes = if b.bit()? == 0 { 1 } else if b.bit()? == 0 { 2 } else {
                    match b.bits(2)? { 3 => match b.bits(5)? { 31 => 37 + b.bits(7)?, n => 6 + n }, n => 3 + n }
                } as usize;
                while b.bit()? == 1 {
                    block.long += 1;
                }
                let mut lens = vec![];
                while passes > 0 {
                    if block.runs.last().is_none_or(|r| r.passes == r.most) {
                        let had: usize = block.runs.iter().map(|r| r.passes).sum();
                        let most = if style & 4 != 0 { 1 } else if style & 1 != 0 { if had == 0 { 10 } else if had % 3 == 1 { 2 } else { 1 } } else { usize::MAX };
                        block.runs.push(Run { passes: 0, most, data: vec![] });
                    }
                    let i = block.runs.len() - 1;
                    let run = &mut block.runs[i];
                    let n = passes.min(run.most - run.passes);
                    let bits = block.long + n.ilog2();
                    if bits > 31 {
                        return Err(BAD);
                    }
                    lens.push((i, b.bits(bits)? as usize));
                    run.passes += n;
                    passes -= n;
                }
                came.push((i, k, lens));
            }
        }
    }
    let mut at = b.at;
    if at > 0 && data[at - 1] == 0xff {
        at += 1;
    }
    let mut rest = data.get(at..).unwrap_or(&[]);
    rest = rest.strip_prefix(&[0xff, 0x92]).unwrap_or(rest);
    for (i, k, lens) in came {
        for (run, len) in lens {
            let some = rest.get(..len);
            p.bands[i].3[k].runs[run].data.push(some.unwrap_or(rest));
            rest = rest.get(len..).ok_or(BAD)?;
        }
    }
    Ok(rest)
}

// every packet of a tile, in its order (B.12). False: they ended early
fn packets<'a>(data: &'a [u8], how: &How, parts: &mut [Vec<Level<'a>>], cancel: &Cancel) -> Result<bool> {
    let most = parts.iter().map(Vec::len).max().unwrap_or(0);
    let all = Turn { levels: (0, most), parts: (0, parts.len()), layers: how.layers, order: how.order };
    let turns = if how.turns.is_empty() { vec![all] } else { how.turns.clone() };
    let mut rest = data;
    for t in turns {
        let mut list: Vec<(usize, usize, usize, (usize, usize))> = vec![];
        for (c, levels) in parts.iter().enumerate().take(t.parts.1).skip(t.parts.0) {
            for (r, l) in levels.iter().enumerate().take(t.levels.1).skip(t.levels.0) {
                list.extend(l.precincts.iter().enumerate().map(|(p, at)| (c, r, p, (at.at.1, at.at.0))));
            }
        }
        match t.order {
            0 | 1 => list.sort_by_key(|(c, r, p, _)| (*r, *c, *p)),
            2 => list.sort_by_key(|(c, r, p, at)| (*r, *at, *c, *p)),
            3 => list.sort_by_key(|(c, r, p, at)| (*at, *c, *r, *p)),
            4 => list.sort_by_key(|(c, r, p, at)| (*c, *at, *r, *p)),
            _ => return Err(BAD),
        }
        let layers = t.layers.min(how.layers);
        let mut one = |(c, r, p): (usize, usize, usize), layer: usize| -> Result<bool> {
            let l = &mut parts[c][r];
            let precinct = &mut l.precincts[p];
            if precinct.layers != layer {
                return Ok(true);
            }
            if rest.is_empty() {
                return Ok(false);
            }
            precinct.layers += 1;
            let style = how.coding[c].as_ref().ok_or(BAD)?.style;
            match packet(rest, precinct, layer, &l.bands, style) {
                Ok(r) => rest = r,
                Err(_) => return Ok(false),
            }
            Ok(true)
        };
        if t.order == 0 {
            for layer in 0..layers {
                cancel.check()?;
                for (c, r, p, _) in &list {
                    if !one((*c, *r, *p), layer)? {
                        return Ok(false);
                    }
                }
            }
        } else {
            // the layers inside of the rest; in the second order inside of the level alone
            let group = |a: &(usize, usize, usize, (usize, usize)), b: &(usize, usize, usize, (usize, usize))| t.order == 1 && a.1 == b.1;
            for some in list.chunk_by(group) {
                cancel.check()?;
                for layer in 0..layers {
                    for (c, r, p, _) in some {
                        if !one((*c, *r, *p), layer)? {
                            return Ok(false);
                        }
                    }
                }
            }
        }
    }
    Ok(true)
}

// ---- the bits of a block (annex D)

// what is known of a sample: its eight neighbours that are something, the signs of the four beside it, itself
const W: u16 = 1;
const E: u16 = 2;
const N: u16 = 4;
const S: u16 = 8;
const NW: u16 = 16;
const NE: u16 = 32;
const SW: u16 = 64;
const SE: u16 = 128;
const AROUND: u16 = 255;
const SIGNS: u16 = 8;
const IS: u16 = 1 << 12;
const SEEN: u16 = 1 << 13;
const BEFORE: u16 = 1 << 14;
const MINUS: u16 = 1 << 15;

// for each kind of band, the context of a sample by its neighbours (table D.1)
fn near() -> &'static [[u8; 256]; 4] {
    static NEAR: std::sync::OnceLock<[[u8; 256]; 4]> = std::sync::OnceLock::new();
    NEAR.get_or_init(|| {
        let mut t = [[0; 256]; 4];
        for (kind, t) in t.iter_mut().enumerate() {
            for (f, c) in t.iter_mut().enumerate() {
                let n = |m: u16| (f as u16 & m).count_ones();
                let (mut h, mut v, d) = (n(W | E), n(N | S), n(NW | NE | SW | SE));
                if kind == 1 {
                    std::mem::swap(&mut h, &mut v);
                }
                *c = if kind == 3 {
                    match (d, h + v) { (3.., _) => 8, (2, 1..) => 7, (2, 0) => 6, (1, 2..) => 5, (1, 1) => 4, (1, 0) => 3, (0, n) => n.min(2) as u8 }
                } else {
                    match (h, v, d) { (2.., ..) => 8, (1, 1.., _) => 7, (1, 0, 1..) => 6, (1, 0, 0) => 5, (0, 2.., _) => 4, (0, 1, _) => 3, (0, 0, d) => d.min(2) as u8 }
                };
            }
        }
        t
    })
}

enum Source<'a> {
    Mq(Mq<'a>),
    Raw(Heads<'a>),
}

struct Bench {
    w: usize,
    h: usize,
    // one more on every side
    wide: usize,
    known: Vec<u16>,
    // in halves, so that what is not known yet lies in the middle
    px: Vec<u32>,
    cx: [Cx; 19],
    joined: Vec<u8>,
}

impl Bench {
    fn fresh() -> [Cx; 19] {
        let mut c = [Cx::default(); 19];
        (c[0], c[17], c[18]) = (Cx::at(4), Cx::at(3), Cx::at(46));
        c
    }
    fn found(&mut self, i: usize, at: usize, minus: bool, plane: u32) {
        let w = self.wide;
        let k = &mut self.known;
        k[i] |= IS | if minus { MINUS } else { 0 };
        for (j, side) in [(i + 1, W), (i - 1, E), (i + w, N), (i - w, S)] {
            k[j] |= side | if minus { side << SIGNS } else { 0 };
        }
        k[i + w + 1] |= NW;
        k[i + w - 1] |= NE;
        k[i - w + 1] |= SW;
        k[i - w - 1] |= SE;
        self.px[at] = 3 << plane;
    }
    fn sign(&mut self, f: u16, src: &mut Source) -> bool {
        match src {
            Source::Raw(b) => b.raw(),
            Source::Mq(mq) => {
                let one = |side: u16| if f & side == 0 { 0 } else if f & side << SIGNS == 0 { 1i8 } else { -1 };
                let (h, v) = ((one(W) + one(E)).clamp(-1, 1), (one(N) + one(S)).clamp(-1, 1));
                let (c, turn) = match (h, v) { (1, 1) => (13, 0), (1, 0) => (12, 0), (1, _) => (11, 0), (0, 1) => (10, 0), (0, 0) => (9, 0), (0, _) => (10, 1), (_, 1) => (11, 1), (_, 0) => (12, 1), _ => (13, 1) };
                mq.bit(&mut self.cx[c]) ^ turn == 1
            }
        }
    }
    // the three passes over a plane: those beside something, those that are something, and the rest
    fn pass(&mut self, which: usize, plane: u32, near: &[u8; 256], src: &mut Source, causal: bool) {
        let (w, wide) = (self.w, self.wide);
        for top in (0..self.h).step_by(4) {
            let end = (top + 4).min(self.h);
            for x in 0..self.w {
                let mut y = top;
                let place = |y: usize| ((y + 1) * wide + x + 1, y * w + x);
                // what lies in the next four rows is not looked at
                let mask = |y: usize| if causal && y + 1 == top + 4 { !(S | SW | SE | S << SIGNS) } else { !0 };
                if which == 2 && end - top == 4 && (top..end).all(|y| self.known[place(y).0] & mask(y) & (AROUND | IS | SEEN) == 0) {
                    let Source::Mq(mq) = src else { return };
                    if mq.bit(&mut self.cx[17]) == 0 {
                        continue;
                    }
                    let skip = mq.bit(&mut self.cx[18]) << 1 | mq.bit(&mut self.cx[18]);
                    y += usize::from(skip);
                    let (i, at) = place(y);
                    let minus = self.sign(self.known[i] & mask(y), src);
                    self.found(i, at, minus, plane);
                    y += 1;
                }
                while y < end {
                    let (i, at) = ((y + 1) * self.wide + x + 1, y * self.w + x);
                    let f = self.known[i] & mask(y);
                    y += 1;
                    if which == 1 {
                        if f & (IS | SEEN) != IS {
                            continue;
                        }
                        let c = if f & BEFORE != 0 { 16 } else { 14 + usize::from(f & AROUND != 0) };
                        let bit = match src { Source::Mq(mq) => mq.bit(&mut self.cx[c]) == 1, Source::Raw(b) => b.raw() };
                        if bit { self.px[at] += 1 << plane } else { self.px[at] -= 1 << plane }
                        self.known[i] |= BEFORE;
                        continue;
                    }
                    if f & IS != 0 || (which == 0 && f & AROUND == 0) || (which == 2 && f & SEEN != 0) {
                        continue;
                    }
                    let bit = match src { Source::Mq(mq) => mq.bit(&mut self.cx[usize::from(near[usize::from(f & AROUND)])]) == 1, Source::Raw(b) => b.raw() };
                    if bit {
                        let minus = self.sign(f, src);
                        self.found(i, at, minus, plane);
                    }
                    if which == 0 {
                        self.known[i] |= SEEN;
                    }
                }
            }
        }
        if which == 2 {
            self.known.iter_mut().for_each(|k| *k &= !SEEN);
        }
    }
    fn block(&mut self, b: &Block, band: &Band, style: u8, shift: u32) -> Result<()> {
        (self.w, self.h, self.wide) = (b.at.w(), b.at.h(), b.at.w() + 2);
        self.known.clear();
        self.known.resize(self.wide * (self.h + 2), 0);
        self.px.clear();
        self.px.resize(self.w * self.h, 0);
        self.cx = Bench::fresh();
        let Some(planes) = b.empty.and_then(|e| band.planes.checked_sub(e)).filter(|p| *p > 0) else { return Ok(()) };
        if planes > 30 {
            return Err(BAD);
        }
        let mut pass = 2;
        let mut joined = std::mem::take(&mut self.joined);
        for run in &b.runs {
            joined.clear();
            run.data.iter().for_each(|d| joined.extend_from_slice(d));
            let raw = style & 1 != 0 && pass >= 12 && pass % 3 != 2;
            let mut src = if raw { Source::Raw(Heads { data: &joined, at: 0, left: 0 }) } else { Source::Mq(Mq::new(&joined)) };
            for _ in 0..run.passes {
                let Some(plane) = (planes - 1).checked_sub(pass as u32 / 3) else { break };
                self.pass(pass % 3, plane, &near()[band.kind], &mut src, style & 8 != 0);
                if let (2, 0x20, Source::Mq(mq)) = (pass % 3, style & 0x20, &mut src) {
                    (0..4).for_each(|_| { mq.bit(&mut self.cx[18]); });
                }
                if style & 2 != 0 {
                    self.cx = Bench::fresh();
                }
                pass += 1;
            }
        }
        self.joined = joined;
        if shift > 0 {
            // the part that was to come first was lifted over the rest
            self.px.iter_mut().filter(|v| **v >> 1 >= 1 << shift.min(30)).for_each(|v| *v >>= shift);
        }
        Ok(())
    }
}

// ---- from bands to a picture (annexes E and F)

/// A sample of the way back: whole numbers where nothing may be lost, others where it was
trait Num: Copy + Default + Send + Sync {
    fn of(half: u32, minus: bool, step: f32) -> Self;
    /// the way back of one row or column: `step(odd, f)` is asked to change every sample of that kind by its neighbours
    fn back(step: impl FnMut(bool, fn(Self, Self, Self) -> Self));
    fn halved(self) -> Self;
}

impl Num for i32 {
    fn of(half: u32, minus: bool, _: f32) -> i32 {
        let v = (half >> 1) as i32;
        if minus { -v } else { v }
    }
    fn back(mut step: impl FnMut(bool, fn(i32, i32, i32) -> i32)) {
        step(false, |v, a, b| v.wrapping_sub(a.wrapping_add(b).wrapping_add(2) >> 2));
        step(true, |v, a, b| v.wrapping_add(a.wrapping_add(b) >> 1));
    }
    fn halved(self) -> i32 {
        self / 2
    }
}

impl Num for f32 {
    fn of(half: u32, minus: bool, step: f32) -> f32 {
        let v = half as f32 * 0.5 * step;
        if minus { -v } else { v }
    }
    fn back(mut step: impl FnMut(bool, fn(f32, f32, f32) -> f32)) {
        step(false, |v, _, _| v * 1.230_174_1);
        step(true, |v, _, _| v * (1.0 / 1.230_174_1));
        step(false, |v, a, b| v - 0.443_506_85 * (a + b));
        step(true, |v, a, b| v - 0.882_911_1 * (a + b));
        step(false, |v, a, b| v + 0.052_980_12 * (a + b));
        step(true, |v, a, b| v + 1.586_134_3 * (a + b));
    }
    fn halved(self) -> f32 {
        self / 2.0
    }
}

// one level up: `px` lies already with the four bands between one another
fn up<T: Num>(px: &mut [T], at: Area, cancel: &Cancel) -> Result<()> {
    let (w, h) = (at.w(), at.h());
    // the one before and after, turned back at the ends
    let beside = |i: usize, n: usize| (if i == 0 { 1 } else { i - 1 }, if i + 1 == n { n - 2 } else { i + 1 });
    for row in px.chunks_exact_mut(w) {
        if w == 1 {
            if at.x0 % 2 == 1 { row[0] = row[0].halved() }
            continue;
        }
        T::back(|odd, f| {
            let mut i = usize::from((at.x0 % 2 == 1) != odd);
            while i < w {
                let (a, b) = beside(i, w);
                row[i] = f(row[i], row[a], row[b]);
                i += 2;
            }
        });
    }
    cancel.check()?;
    if h == 1 {
        if at.y0 % 2 == 1 { px.iter_mut().for_each(|v| *v = v.halved()) }
        return Ok(());
    }
    T::back(|odd, f| {
        let mut i = usize::from((at.y0 % 2 == 1) != odd);
        while i < h {
            let (a, b) = beside(i, h);
            let (before, rest) = px.split_at_mut(i * w);
            let (row, after) = rest.split_at_mut(w);
            let get = |r: usize| -> &[T] { if r < i { &before[r * w..][..w] } else { &after[(r - i - 1) * w..][..w] } };
            for ((v, a), b) in row.iter_mut().zip(get(a)).zip(get(b)) {
                *v = f(*v, *a, *b);
            }
            i += 2;
        }
    });
    cancel.check()
}

// the samples of some blocks, each with its place in the list
type Done<T> = Result<Vec<(usize, Vec<T>)>>;

// a component of a tile, as far up as `most` levels
fn part<T: Num>(levels: &[Level], most: usize, style: u8, shift: u32, cancel: &Cancel) -> Result<Vec<T>> {
    let mut last: Vec<T> = vec![];
    for (r, l) in levels.iter().enumerate().take(most + 1) {
        let (w, h) = (l.at.w(), l.at.h());
        let mut px = vec![T::default(); w * h];
        let blocks: Vec<(&Band, &Block)> = l.precincts.iter().flat_map(|p| p.bands.iter().zip(&l.bands)).flat_map(|((.., blocks), band)| blocks.iter().map(move |b| (band, b))).filter(|(_, b)| !b.runs.is_empty()).collect();
        // the blocks know nothing of one another: they are read side by side
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || -> Done<T> {
            let mut bench = Bench { w: 0, h: 0, wide: 0, known: vec![], px: vec![], cx: Bench::fresh(), joined: vec![] };
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((band, b)) = blocks.get(i) else { return Ok(out) };
                cancel.check()?;
                bench.block(b, band, style, shift)?;
                let known = (0..bench.h).flat_map(|y| &bench.known[(y + 1) * bench.wide + 1..][..bench.w]);
                out.push((i, bench.px.iter().zip(known).map(|(v, k)| T::of(*v, k & MINUS != 0, band.step)).collect()));
            }
        };
        let hands = if blocks.len() < 16 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) };
        let done: Vec<Done<T>> = if hands == 1 { vec![work()] } else {
            std::thread::scope(|s| {
                let all: Vec<_> = (0..hands).map(|_| s.spawn(work)).collect();
                all.into_iter().map(|t| t.join().unwrap_or(Err(BAD))).collect()
            })
        };
        // each band has its own places between the others
        let spread = usize::from(r > 0);
        for d in done {
            for (i, block) in d? {
                let (band, b) = blocks[i];
                let (ox, oy) = (band.kind & 1, band.kind >> 1);
                for (y, row) in block.chunks_exact(b.at.w()).enumerate() {
                    let to = (((b.at.y0 + y) << spread) + oy - l.at.y0) * w + (b.at.x0 << spread) + ox - l.at.x0;
                    for (x, v) in row.iter().enumerate() {
                        px[to + (x << spread)] = *v;
                    }
                }
            }
        }
        if r > 0 && w * h > 0 {
            let small = levels[r - 1].at;
            for (y, row) in last.chunks_exact(small.w().max(1)).enumerate() {
                let to = (((small.y0 + y) << 1) - l.at.y0) * w + (small.x0 << 1) - l.at.x0;
                for (x, v) in row.iter().enumerate() {
                    px[to + 2 * x] = *v;
                }
            }
            up(&mut px, l.at, cancel)?;
        }
        last = px;
    }
    Ok(last)
}

/// `most`: how many samples it need have across and down, if not all of them
pub fn decode(file: &[u8], most: Option<(f64, f64)>, pixels: u64, cancel: &Cancel) -> Result<Jpx> {
    let boxes = Boxes::read(file)?;
    let b = boxes.stream;
    if !b.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        return Err(BAD);
    }
    let size = |i: usize| be(b, 8 + 4 * i, 4);
    let whole = Area { x1: size(0)?, y1: size(1)?, x0: size(2)?, y0: size(3)? };
    let (tw, th, tx, ty) = (size(4)?, size(5)?, size(6)?, size(7)?);
    let n = be(b, 40, 2)?;
    if whole.w() == 0 || whole.h() == 0 || tw == 0 || th == 0 || tx > whole.x0 || ty > whole.y0 || tx + tw <= whole.x0 || ty + th <= whole.y0 || !(1..=64).contains(&n) {
        return Err(BAD);
    }
    if (whole.w() as u64).saturating_mul(whole.h() as u64).saturating_mul(n as u64) > pixels {
        return Err(Error::Limit("the size of a picture"));
    }
    let parts: Vec<Part> = (0..n).map(|i| {
        let d = be(b, 42 + 3 * i, 1)?;
        let p = Part { depth: (d as u32 & 127) + 1, dx: be(b, 43 + 3 * i, 1)?, dy: be(b, 44 + 3 * i, 1)? };
        if p.depth > 16 || p.dx == 0 || p.dy == 0 { Err(BAD) } else { Ok(p) }
    }).collect::<Result<_>>()?;
    let across = (whole.x1 - tx).div_ceil(tw);
    let count = across.checked_mul((whole.y1 - ty).div_ceil(th)).filter(|n| *n <= 65535).ok_or(BAD)?;
    let mut main = How { order: 0, layers: 1, mixed: false, coding: vec![None; n], steps: vec![None; n], own: vec![(false, false); n], shift: vec![0; n], turns: vec![] };
    let mut tiles: Vec<Tile> = (0..count).map(|_| Tile { how: None, data: vec![] }).collect();
    let mut damaged = false;

    // the markers, up to where the bytes end
    let mut at = 2;
    let mut read = || -> Result<()> {
        let mut tile: Option<(usize, usize)> = None;
        loop {
            cancel.check()?;
            let (mark, kind) = (be(b, at, 1)?, be(b, at + 1, 1)? as u8);
            if mark != 0xff {
                return Err(BAD);
            }
            match (kind, tile) {
                (0xd9, _) => return Ok(()),
                (0x90, None) => {
                    let (i, len) = (be(b, at + 4, 2)?, be(b, at + 6, 4)?);
                    let t = tiles.get_mut(i).ok_or(BAD)?;
                    t.how.get_or_insert_with(|| {
                        // what the main head says of one component gives way to what the tile says of all
                        let mut h = main.clone();
                        h.own.fill((false, false));
                        h
                    });
                    tile = Some((i, if len == 0 { b.len() } else { at + len }));
                    at += 12;
                }
                (0x93, Some((i, end))) => {
                    at += 2;
                    let end = end.max(at);
                    tiles[i].data.push(&b[at..end.min(b.len())]);
                    if end > b.len() {
                        return Err(BAD);
                    }
                    at = end;
                    tile = None;
                    if at == b.len() {
                        return Ok(());
                    }
                }
                _ => {
                    let len = be(b, at + 2, 2)?.max(2);
                    let body = b.get(at + 4..at + 2 + len).ok_or(BAD)?;
                    match tile {
                        Some((i, _)) => if let Some(h) = &mut tiles[i].how { h.marker(kind, body)? },
                        None => main.marker(kind, body)?,
                    }
                    at += 2 + len;
                }
            }
        }
    };
    match read() {
        Err(e) if e != BAD => return Err(e),
        r => damaged |= r.is_err(),
    }

    // how many levels are not needed. One more than that is read: the samples of a level lie at the corners of
    // those they stand for, and the mean of four of them is where it should be
    let least = main.coding.iter().chain(tiles.iter().filter_map(|t| t.how.as_ref()).flat_map(|h| &h.coding)).flatten().map(|c| c.levels).min().unwrap_or(0);
    let less = most.map_or(0, |(a, d)| (whole.w() as f64 / a.max(1.0)).min(whole.h() as f64 / d.max(1.0)).max(1.0).log2() as usize).saturating_sub(1).min(least);
    let small = |a: Area, p: &Part| a.each(|v, x| shr_up(v.div_ceil(if x { p.dx } else { p.dy }), less));
    let mut planes: Vec<(Area, Vec<u16>)> = parts.iter().map(|p| { let a = small(whole, p); (a, vec![0; a.w() * a.h()]) }).collect();
    let mut room = PARTS;
    for (i, t) in tiles.iter().enumerate() {
        cancel.check()?;
        let Some(how) = t.how.as_ref().filter(|_| !t.data.is_empty()) else { damaged = true; continue };
        let (p, q) = (i % across, i / across);
        let area = Area { x0: (tx + p * tw).max(whole.x0), y0: (ty + q * th).max(whole.y0), x1: (tx + (p + 1) * tw).min(whole.x1), y1: (ty + (q + 1) * th).min(whole.y1) };
        let mut tile: Vec<Vec<Level>> = vec![];
        for (c, p) in parts.iter().enumerate() {
            let (Some(coding), Some(steps)) = (&how.coding[c], &how.steps[c]) else { return Err(BAD) };
            tile.push(levels(area, p, coding, steps, how.shift[c], &mut room)?);
        }
        let data = t.data.concat();
        damaged |= !packets(&data, how, &mut tile, cancel)?;
        room = PARTS;
        // the components, the first three mixed again if they were
        enum Px { Exact(Vec<i32>), Near(Vec<f32>) }
        let mut px = vec![];
        for (c, l) in tile.iter().enumerate() {
            let Some(coding) = &how.coding[c] else { return Err(BAD) };
            let up_to = coding.levels - less;
            px.push(if coding.exact { Px::Exact(part(l, up_to, coding.style, how.shift[c], cancel)?) } else { Px::Near(part(l, up_to, coding.style, how.shift[c], cancel)?) });
        }
        if how.mixed {
            match &mut px[..] {
                [Px::Exact(a), Px::Exact(b), Px::Exact(c), ..] if a.len() == b.len() && a.len() == c.len() => {
                    for ((a, b), c) in a.iter_mut().zip(b).zip(c) {
                        let g = a.wrapping_sub(b.wrapping_add(*c) >> 2);
                        (*a, *b, *c) = (c.wrapping_add(g), g, b.wrapping_add(g));
                    }
                }
                [Px::Near(a), Px::Near(b), Px::Near(c), ..] if a.len() == b.len() && a.len() == c.len() => {
                    for ((a, b), c) in a.iter_mut().zip(b).zip(c) {
                        (*a, *b, *c) = (*a + 1.402 * *c, *a - 0.344_136 * *b - 0.714_136 * *c, *a + 1.772 * *b);
                    }
                }
                _ => return Err(BAD),
            }
        }
        for ((part, (all, out)), px) in parts.iter().zip(&mut planes).zip(&px) {
            let here = small(area, part);
            let (mid, top) = (1i32 << (part.depth - 1), (1i32 << part.depth) - 1);
            let mut put = |k: usize, v: i32| out[(here.y0 - all.y0 + k / here.w()) * all.w() + here.x0 - all.x0 + k % here.w()] = v.saturating_add(mid).clamp(0, top) as u16;
            match px {
                Px::Exact(p) => p.iter().enumerate().for_each(|(k, v)| put(k, *v)),
                Px::Near(p) => p.iter().enumerate().for_each(|(k, v)| put(k, v.round() as i32)),
            }
        }
    }

    // every plane at the picture's own size
    let all = whole.each(|v, _| shr_up(v, less));
    let (w, h) = (all.w(), all.h());
    let planes: Vec<Plane> = parts.iter().zip(planes).map(|(p, (a, px))| {
        if p.dx == 1 && p.dy == 1 {
            return Plane { depth: p.depth, px };
        }
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            let row = ((y + all.y0) / p.dy).saturating_sub(a.y0).min(a.h().saturating_sub(1)) * a.w();
            out.extend((0..w).map(|x| px.get(row + ((x + all.x0) / p.dx).saturating_sub(a.x0).min(a.w().saturating_sub(1))).copied().unwrap_or(0)));
        }
        Plane { depth: p.depth, px: out }
    }).collect();
    boxes.picture(w, h, planes, damaged)
}

// ---- the file around it (annex I)

struct Boxes<'a> {
    stream: &'a [u8],
    colours: Option<Colours>,
    // how many bits each column has, and the rows
    palette: Option<(Vec<u32>, Vec<Vec<u16>>)>,
    // for each channel: of which component, and by which column of the palette
    from: Vec<(usize, Option<usize>)>,
    // for each channel: its kind, and the colour it stands for
    means: Vec<(usize, usize, usize)>,
}

impl<'a> Boxes<'a> {
    fn read(file: &'a [u8]) -> Result<Boxes<'a>> {
        let mut out = Boxes { stream: file, colours: None, palette: None, from: vec![], means: vec![] };
        if !file.starts_with(&[0xff, 0x4f]) {
            out.stream = &[];
            out.walk(file, 0)?;
        }
        Ok(out)
    }
    fn walk(&mut self, b: &'a [u8], depth: usize) -> Result<()> {
        let mut at = 0;
        while at + 8 <= b.len() {
            let (from, len) = match be(b, at, 4)? { 0 => (8, b.len() - at), 1 => (16, be(b, at + 8, 8)?), n => (8, n) };
            let end = at.checked_add(len).ok_or(BAD)?.min(b.len());
            let body = b.get(at + from..end).ok_or(BAD)?;
            match &b[at + 4..at + 8] {
                b"jp2h" if depth == 0 => self.walk(body, 1)?,
                b"jp2c" if self.stream.is_empty() => self.stream = body,
                b"colr" if self.colours.is_none() && be(body, 0, 1)? == 1 => {
                    self.colours = match be(body, 3, 4)? { 12 => Some(Colours::Cmyk), 16 => Some(Colours::Rgb), 17 => Some(Colours::Gray), 18 => Some(Colours::Ycc), _ => None };
                }
                b"pclr" => {
                    let (rows, columns) = (be(body, 0, 2)?, be(body, 2, 1)?);
                    let depths = (0..columns).map(|i| Ok((be(body, 3 + i, 1)? as u32 & 127) + 1)).collect::<Result<Vec<_>>>()?;
                    if rows > 1024 || depths.iter().any(|d| *d > 16) {
                        return Err(BAD);
                    }
                    let mut at = 3 + columns;
                    let mut table = vec![];
                    for _ in 0..rows {
                        table.push(depths.iter().map(|d| { let n = d.div_ceil(8) as usize; at += n; Ok(be(body, at - n, n)? as u16) }).collect::<Result<Vec<_>>>()?);
                    }
                    self.palette = Some((depths, table));
                }
                b"cmap" => self.from = body.chunks_exact(4).map(|c| (usize::from(c[0]) << 8 | usize::from(c[1]), (c[2] == 1).then_some(usize::from(c[3])))).collect(),
                b"cdef" => self.means = body.get(2..).ok_or(BAD)?.chunks_exact(6).map(|c| { let n = |i: usize| usize::from(c[i]) << 8 | usize::from(c[i + 1]); (n(0), n(2), n(4)) }).collect(),
                _ => {}
            }
            at = end.max(at + 8);
        }
        Ok(())
    }
    fn picture(&self, w: usize, h: usize, planes: Vec<Plane>, damaged: bool) -> Result<Jpx> {
        let mut planes = planes;
        if let Some((depths, table)) = self.palette.as_ref().filter(|(_, t)| !t.is_empty()) {
            planes = self.from.iter().map(|(c, column)| {
                let p = planes.get(*c).ok_or(BAD)?;
                let Some(k) = column else { return Ok(p.clone()) };
                let depth = *depths.get(*k).ok_or(BAD)?;
                Ok(Plane { depth, px: p.px.iter().map(|v| table[usize::from(*v).min(table.len() - 1)][*k]).collect() })
            }).collect::<Result<_>>()?;
        }
        let mut alpha = None;
        if !self.means.is_empty() {
            // the colours in their order, then what is not said
            let mut order: Vec<(usize, usize)> = vec![];
            for i in 0..planes.len() {
                match self.means.iter().find(|m| m.0 == i) {
                    Some((_, 0, of)) => order.push((*of, i)),
                    Some((_, 1, _)) => alpha = Some(i),
                    Some(_) => {}
                    None => order.push((usize::MAX, i)),
                }
            }
            order.sort();
            let all = planes;
            planes = order.iter().map(|(_, i)| all[*i].clone()).collect();
            return Ok(Jpx { w, h, planes, alpha: alpha.map(|i| all[i].clone()), colours: self.colours, damaged });
        }
        Ok(Jpx { w, h, planes, alpha: None, colours: self.colours, damaged })
    }
}
