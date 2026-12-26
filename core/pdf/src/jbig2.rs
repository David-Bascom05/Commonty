//! JBIG2 pictures (`JBIG2Decode`, 7.4.7): ITU-T T.88 as a PDF holds it, segments without a file's header, with
//! the shared ones (`JBIG2Globals`) before them. Everything of the standard but colour and the twelve-pixel
//! template. What it may cost is counted (`Work`): a few bytes can ask for any number of pixels.
use crate::cancel::Cancel;
use crate::error::{Error, Result};
use crate::fax;
use crate::mq::{Cx, Mq};
use std::collections::HashMap;
use std::rc::Rc;

const BAD: Error = Error::Unsupported("a JBIG2 picture that is damaged or of a rare kind");

/// One byte for each sample, 1 is black
#[derive(Clone, Debug, PartialEq)]
struct Map {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Map {
    fn get(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 { 0 } else { self.px[y as usize * self.w + x as usize] }
    }
    fn put(&mut self, from: &Map, x: i64, y: i64, how: u8) {
        for sy in 0.max(-y)..(from.h as i64).min(self.h as i64 - y) {
            let (a, b) = (0.max(-x), (from.w as i64).min(self.w as i64 - x));
            if a >= b {
                return;
            }
            let src = &from.px[sy as usize * from.w..][a as usize..b as usize];
            let to = &mut self.px[(sy + y) as usize * self.w + (x + a) as usize..];
            for (t, s) in to.iter_mut().zip(src) {
                *t = match how { 0 => *t | s, 1 => *t & s, 2 => *t ^ s, 3 => 1 - (*t ^ s), _ => *s };
            }
        }
    }
    fn part(&self, x: i64, w: usize) -> Map {
        let mut m = Map { w, h: self.h, px: vec![0; w * self.h] };
        m.put(self, -x, 0, 4);
        m
    }
}

/// What may still be spent, in samples, and the stop
struct Work<'a> {
    left: u64,
    cancel: &'a Cancel,
}

impl Work<'_> {
    fn spend(&mut self, n: u64) -> Result<()> {
        self.cancel.check()?;
        self.left = self.left.checked_sub(n).ok_or(Error::Limit("the size of a picture"))?;
        Ok(())
    }
    fn map(&mut self, w: usize, h: usize, fill: u8) -> Result<Map> {
        let n = (w as u64).saturating_mul(h as u64);
        self.spend(n.saturating_add(64))?;
        Ok(Map { w, h, px: vec![fill; n as usize] })
    }
}

/// Whole bytes and single bits, front to back
#[derive(Clone)]
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, at: 0 }
    }
    fn bit(&mut self) -> Result<u32> {
        let b = *self.data.get(self.at / 8).ok_or(BAD)?;
        self.at += 1;
        Ok(u32::from(b >> (7 - (self.at - 1) % 8) & 1))
    }
    fn bits(&mut self, n: u32) -> Result<u32> {
        (0..n).try_fold(0, |v, _| Ok(v << 1 | self.bit()?))
    }
    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.bits(8)? as u8)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(self.bits(16)? as u16)
    }
    fn u32(&mut self) -> Result<u32> {
        self.bits(32)
    }
    fn rest(&self) -> &'a [u8] {
        self.data.get(self.at.div_ceil(8)..).unwrap_or(&[])
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let b = self.rest().get(..n).ok_or(BAD)?;
        self.at = (self.at.div_ceil(8) + n) * 8;
        Ok(b)
    }
    // places of the pixels a template leaves open
    fn places<const N: usize>(&mut self) -> Result<[(i64, i64); N]> {
        let mut a = [(0, 0); N];
        for p in &mut a {
            *p = (i64::from(self.u8()? as i8), i64::from(self.u8()? as i8));
        }
        Ok(a)
    }
}

// ---- numbers (annexes A and B)

/// The contexts of one kind of number
struct Num(Vec<Cx>);

impl Num {
    fn new() -> Num {
        Num(vec![Cx::default(); 512])
    }
    /// `None`: the mark that none follows
    fn read(&mut self, mq: &mut Mq) -> Option<i64> {
        let mut prev = 1usize;
        let mut bit = || {
            let b = mq.bit(&mut self.0[prev]);
            prev = if prev < 256 { prev << 1 | usize::from(b) } else { (prev << 1 | usize::from(b)) & 511 | 256 };
            i64::from(b)
        };
        let minus = bit() == 1;
        let (mut n, mut from) = (32, 4436);
        for (bits, low) in [(2, 0), (4, 4), (6, 20), (8, 84), (12, 340)] {
            if bit() == 0 {
                (n, from) = (bits, low);
                break;
            }
        }
        let v = from + (0..n).fold(0, |v, _| v << 1 | bit());
        match (minus, v) { (true, 0) => None, (true, v) => Some(-v), (false, v) => Some(v) }
    }
}

fn which(mq: &mut Mq, cx: &mut [Cx], bits: u32) -> usize {
    (0..bits).fold(1, |v, _| v << 1 | usize::from(mq.bit(&mut cx[v]))) - (1 << bits)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    /// the first of a run, and how many bits say which of it
    From(i64, u32),
    /// that much or less
    Down(i64),
    /// none follows
    End,
}

#[derive(Clone, Debug)]
struct Table(Vec<(u32, u32, Of)>);

impl Table {
    // codes by their lengths (B.3): a line of no length has none
    fn new(lines: &[(u32, Of)]) -> Table {
        let mut out = vec![];
        let mut code = 0u64;
        for len in 1..=32 {
            code <<= 1;
            for (_, of) in lines.iter().filter(|l| l.0 == len) {
                out.push((len, code as u32, *of));
                code += 1;
            }
        }
        Table(out)
    }
    fn read(&self, b: &mut Bits) -> Result<Option<i64>> {
        let (mut code, mut len, mut i) = (0, 0, 0);
        while i < self.0.len() {
            while len < self.0[i].0 {
                code = code << 1 | b.bit()?;
                len += 1;
            }
            while i < self.0.len() && self.0[i].0 == len {
                if self.0[i].1 == code {
                    return Ok(match self.0[i].2 {
                        Of::From(low, bits) => Some(low + i64::from(b.bits(bits)?)),
                        Of::Down(high) => Some(high - i64::from(b.bits(32)?)),
                        Of::End => None,
                    });
                }
                i += 1;
            }
        }
        Err(BAD)
    }
    /// The standard's own, B.1 to B.15
    fn own(n: usize) -> Table {
        let (low, runs, down, up, end) = OWN[n - 1];
        let mut at = low;
        let mut lines: Vec<(u32, Of)> = runs.iter().map(|(len, bits)| { let l = (*len, Of::From(at, *bits)); at += 1 << bits; l }).collect();
        lines.extend((down > 0).then_some((down, Of::Down(low - 1))));
        lines.extend((up > 0).then_some((up, Of::From(at, 32))));
        lines.extend((end > 0).then_some((end, Of::End)));
        Table::new(&lines)
    }
    /// One the file brings (B.2)
    fn of(b: &mut Bits) -> Result<Table> {
        let flags = u32::from(b.u8()?);
        let (len, bits) = ((flags >> 1 & 7) + 1, (flags >> 4 & 7) + 1);
        let (low, high) = (i64::from(b.u32()? as i32), i64::from(b.u32()? as i32));
        let (mut at, mut lines) = (low, vec![]);
        while at < high {
            let l = b.bits(len)?;
            let n = b.bits(bits)?;
            if n > 32 || lines.len() > 1 << 16 {
                return Err(BAD);
            }
            lines.push((l, Of::From(at, n)));
            at += 1 << n;
        }
        lines.push((b.bits(len)?, Of::Down(low - 1)));
        lines.push((b.bits(len)?, Of::From(high, 32)));
        if flags & 1 == 1 {
            lines.push((b.bits(len)?, Of::End));
        }
        Ok(Table::new(&lines))
    }
}

// from which number on; the code's length and the bits after it, run by run; the lengths for lower, higher, no more
type Own = (i64, &'static [(u32, u32)], u32, u32, u32);
const OWN: [Own; 15] = [
    (0, &[(1, 4), (2, 8), (3, 16)], 0, 3, 0),
    (0, &[(1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], 0, 6, 6),
    (-256, &[(8, 8), (1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], 8, 7, 6),
    (1, &[(1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], 0, 5, 0),
    (-255, &[(7, 8), (1, 0), (2, 0), (3, 0), (4, 3), (5, 6)], 7, 6, 0),
    (-2048, &[(5, 10), (4, 9), (4, 8), (4, 7), (5, 6), (5, 5), (4, 5), (2, 7), (3, 7), (3, 8), (4, 9), (4, 10)], 6, 6, 0),
    (-1024, &[(4, 9), (3, 8), (4, 7), (5, 6), (5, 5), (4, 5), (4, 5), (5, 5), (5, 6), (4, 7), (3, 8), (3, 9), (3, 10)], 5, 5, 0),
    (-15, &[(8, 3), (9, 1), (8, 1), (9, 0), (7, 0), (4, 0), (2, 1), (5, 0), (6, 0), (3, 4), (6, 1), (4, 4), (4, 5), (5, 6), (5, 7), (6, 7), (7, 8), (6, 10)], 9, 9, 2),
    (-31, &[(8, 4), (9, 2), (8, 2), (9, 1), (7, 1), (4, 1), (3, 1), (3, 1), (5, 1), (6, 1), (3, 5), (6, 2), (4, 5), (4, 6), (5, 7), (5, 8), (6, 8), (7, 9), (6, 11)], 9, 9, 2),
    (-21, &[(7, 4), (8, 0), (7, 0), (5, 0), (2, 2), (5, 0), (6, 0), (7, 0), (8, 0), (2, 6), (5, 5), (6, 5), (6, 6), (6, 7), (6, 8), (6, 9), (6, 10), (7, 11)], 8, 8, 2),
    (1, &[(1, 0), (2, 1), (4, 0), (4, 1), (5, 1), (5, 2), (6, 2), (7, 2), (7, 3), (7, 4), (7, 5), (7, 6)], 0, 7, 0),
    (1, &[(1, 0), (2, 0), (3, 1), (5, 0), (5, 1), (6, 1), (7, 0), (7, 1), (7, 2), (7, 3), (7, 4), (8, 5)], 0, 8, 0),
    (1, &[(1, 0), (3, 0), (4, 0), (5, 0), (4, 1), (3, 3), (6, 1), (6, 2), (6, 3), (6, 4), (6, 5), (7, 6)], 0, 7, 0),
    (-2, &[(3, 0), (3, 0), (1, 0), (3, 0), (3, 0)], 0, 0, 0),
    (-24, &[(7, 4), (6, 2), (5, 1), (4, 0), (3, 0), (1, 0), (3, 0), (4, 0), (5, 1), (6, 2), (7, 4)], 7, 7, 0),
];

// ---- pictures sample by sample (6.2 and 6.3)

// for each template: the pixels that come new into the context at every step (bit, place), how many places
// are open, which bits they are, and the context that says "this row is the last one again"
type Template = (&'static [(u32, i64, i64)], &'static [u32], usize);
const TEMPLATES: [Template; 4] = [
    (&[(5, 2, -1), (12, 1, -2)], &[4, 10, 11, 15], 0x9b25),
    (&[(4, 2, -1), (9, 2, -2)], &[3], 0x0795),
    (&[(3, 1, -1), (7, 1, -2)], &[2], 0x00e5),
    (&[(5, 1, -1)], &[4], 0x0195),
];
const SIZE: [u32; 4] = [16, 13, 10, 10];
// where the open places lie if nothing else is said
const USUAL: [&[(i64, i64)]; 4] = [&[(3, -1), (-3, -1), (2, -2), (-2, -2)], &[(3, -1)], &[(2, -1)], &[(2, -1)]];

struct Generic<'s> {
    template: usize,
    again: bool,
    open: Vec<(i64, i64)>,
    skip: Option<&'s Map>,
}

impl Generic<'_> {
    fn read_open(b: &mut Bits, template: usize) -> Result<Vec<(i64, i64)>> {
        Ok(if template == 0 { b.places::<4>()?.to_vec() } else { b.places::<1>()?.to_vec() })
    }
    fn contexts(template: usize) -> Vec<Cx> {
        vec![Cx::default(); 1 << SIZE[template]]
    }
    fn read(&self, w: usize, h: usize, mq: &mut Mq, cx: &mut [Cx], work: &mut Work) -> Result<Map> {
        let mut m = work.map(w, h, 0)?;
        let (news, open, same) = TEMPLATES[self.template];
        let mut news: Vec<(u32, i64, i64)> = news.to_vec();
        for (i, (bit, p)) in open.iter().zip(&self.open).enumerate() {
            // at its usual place a pixel comes by the shift, or is the one that comes new in its row
            if USUAL[self.template][i] != *p || p.0 > 0 {
                news.push((*bit, p.0, p.1));
            }
        }
        if self.open[..] == *USUAL[self.template] {
            // the next one in the row comes by the shift as well
            news.retain(|(bit, ..)| match self.template { 0 => ![5, 12].contains(bit), 1 => *bit != 4, 2 => *bit != 3, _ => *bit != 5 });
        }
        let keep = ((1u32 << SIZE[self.template]) - 1) & !1 & !news.iter().fold(0, |k, n| k | 1 << n.0);
        let mut repeat = 0;
        for y in 0..h as i64 {
            if y % 64 == 0 {
                work.cancel.check()?;
            }
            if self.again {
                repeat ^= mq.bit(&mut cx[same]);
                if repeat == 1 {
                    if y > 0 {
                        let from = (y as usize - 1) * w;
                        m.px.copy_within(from..from + w, from + w);
                    }
                    continue;
                }
            }
            // what the shifts would have brought before the row began
            let mut c = 0u32;
            for x in -8..0 {
                c = c << 1 & keep;
                for (bit, dx, dy) in &news {
                    c |= u32::from(m.get(x + dx, y + dy)) << bit;
                }
            }
            let row = y as usize * w;
            let mut last = 0;
            for x in 0..w as i64 {
                c = c << 1 & keep | last;
                for (bit, dx, dy) in &news {
                    c |= u32::from(m.get(x + dx, y + dy)) << bit;
                }
                last = 0;
                if self.skip.is_some_and(|s| s.get(x, y) == 1) {
                    continue;
                }
                let v = mq.bit(&mut cx[c as usize]);
                m.px[row + x as usize] = v;
                last = u32::from(v);
            }
        }
        Ok(m)
    }
}

fn mmr<'a>(data: &'a [u8], w: usize, h: usize, work: &mut Work) -> Result<(Map, &'a [u8])> {
    let mut m = work.map(w, h, 0)?;
    let f = fax::decode(data, fax::Coding { k: -1, columns: w, aligned: false, marked: false }, h, work.cancel)?;
    if f.damaged {
        return Err(BAD);
    }
    unpack(&f.bits, &mut m);
    Ok((m, &data[f.used..]))
}

fn unpack(bits: &[u8], m: &mut Map) {
    let stride = m.w.div_ceil(8);
    for (i, p) in m.px.iter_mut().enumerate() {
        let (x, y) = (i % m.w, i / m.w);
        *p = bits[y * stride + x / 8] >> (7 - x % 8) & 1;
    }
}

struct Refine {
    template: u8,
    again: bool,
    open: [(i64, i64); 2],
}

impl Refine {
    fn contexts(template: u8) -> Vec<Cx> {
        vec![Cx::default(); if template == 0 { 1 << 13 } else { 1 << 10 }]
    }
    // `from` moved by `dx`, `dy`, made better
    #[allow(clippy::too_many_arguments)]
    fn read(&self, w: usize, h: usize, from: &Map, dx: i64, dy: i64, mq: &mut Mq, cx: &mut [Cx], work: &mut Work) -> Result<Map> {
        let mut m = work.map(w, h, 0)?;
        let mut repeat = 0;
        for y in 0..h as i64 {
            work.cancel.check()?;
            if self.again {
                repeat ^= mq.bit(&mut cx[if self.template == 0 { 0x100 } else { 0x80 }]);
            }
            for x in 0..w as i64 {
                let r = |i: i64, j: i64| usize::from(from.get(x - dx + i, y - dy + j));
                let i = |i: i64, j: i64| usize::from(m.get(x + i, y + j));
                if repeat == 1 {
                    let v = r(0, 0);
                    if (-1..=1).all(|j| (-1..=1).all(|i| r(i, j) == v)) {
                        m.px[y as usize * w + x as usize] = v as u8;
                        continue;
                    }
                }
                let c = if self.template == 0 {
                    let [a, b] = self.open;
                    i(-1, 0) | i(1, -1) << 1 | i(0, -1) << 2 | i(a.0, a.1) << 3 | r(1, 1) << 4 | r(0, 1) << 5 | r(-1, 1) << 6 | r(1, 0) << 7
                        | r(0, 0) << 8 | r(-1, 0) << 9 | r(1, -1) << 10 | r(0, -1) << 11 | r(b.0, b.1) << 12
                } else {
                    i(-1, 0) | i(1, -1) << 1 | i(0, -1) << 2 | i(-1, -1) << 3 | r(1, 1) << 4 | r(0, 1) << 5 | r(1, 0) << 6 | r(0, 0) << 7 | r(-1, 0) << 8 | r(0, -1) << 9
                };
                let v = mq.bit(&mut cx[c]);
                m.px[y as usize * w + x as usize] = v;
            }
        }
        Ok(m)
    }
}

// ---- text: symbols set one after another (6.4)

/// The numbers of a text region: first place, next place, next strip, place in the strip, whether a symbol
/// is refined, and the four numbers of that
struct Said {
    first: Num,
    next: Num,
    strip: Num,
    inside: Num,
    better: Num,
    four: [Num; 4],
    which: Vec<Cx>,
}

impl Said {
    fn new(bits: u32) -> Said {
        Said { first: Num::new(), next: Num::new(), strip: Num::new(), inside: Num::new(), better: Num::new(), four: [Num::new(), Num::new(), Num::new(), Num::new()], which: vec![Cx::default(); 2 << bits] }
    }
}

struct Tables {
    first: Table,
    next: Table,
    strip: Table,
    four: [Table; 4],
    size: Table,
    symbols: Table,
}

enum Coder<'a, 'b> {
    Mq(&'b mut Mq<'a>, &'b mut Said),
    Huff(&'b mut Bits<'a>, &'b Tables),
}

struct Text<'r> {
    w: usize,
    h: usize,
    count: u32,
    strips: u32,
    bits: u32,
    refined: bool,
    refine: &'r Refine,
    fill: u8,
    how: u8,
    turned: bool,
    /// bottom left, top left, bottom right, top right
    corner: u8,
    apart: i64,
}

impl Text<'_> {
    fn read(&self, symbols: &[Rc<Map>], coder: &mut Coder, better: &mut [Cx], work: &mut Work) -> Result<Map> {
        let mut m = work.map(self.w, self.h, self.fill)?;
        let strips = 1i64 << self.strips;
        let first = match coder { Coder::Mq(mq, s) => s.strip.read(mq), Coder::Huff(b, t) => t.strip.read(b)? }.ok_or(BAD)?;
        let (mut top, mut left, mut n) = (-first * strips, 0i64, 0);
        while n < self.count {
            work.spend(16)?;
            let (dt, ds) = match coder {
                Coder::Mq(mq, s) => (s.strip.read(mq), s.first.read(mq)),
                Coder::Huff(b, t) => (t.strip.read(b)?, t.first.read(b)?),
            };
            top += dt.ok_or(BAD)? * strips;
            left += ds.ok_or(BAD)?;
            let mut s = left;
            loop {
                let t = top + if self.strips == 0 { 0 } else { match coder { Coder::Mq(mq, s) => s.inside.read(mq).ok_or(BAD)?, Coder::Huff(b, _) => i64::from(b.bits(self.strips)?) } };
                let id = match coder { Coder::Mq(mq, s) => which(mq, &mut s.which, self.bits), Coder::Huff(b, t) => t.symbols.read(b)?.ok_or(BAD)? as usize };
                let mut sym = symbols.get(id).ok_or(BAD)?.clone();
                let r = self.refined && match coder { Coder::Mq(mq, s) => s.better.read(mq) == Some(1), Coder::Huff(b, _) => b.bit()? == 1 };
                if r {
                    let mut four = [0; 4];
                    for (i, v) in four.iter_mut().enumerate() {
                        *v = match coder { Coder::Mq(mq, s) => s.four[i].read(mq), Coder::Huff(b, t) => t.four[i].read(b)? }.filter(|v| v.abs() < 1 << 20).ok_or(BAD)?;
                    }
                    let [rw, rh, rx, ry] = four;
                    let side = |a: usize, d: i64| usize::try_from(a as i64 + d).map_err(|_| BAD);
                    let (w, h, dx, dy) = (side(sym.w, rw)?, side(sym.h, rh)?, (rw >> 1) + rx, (rh >> 1) + ry);
                    sym = Rc::new(match coder {
                        Coder::Mq(mq, _) => self.refine.read(w, h, &sym, dx, dy, mq, better, work)?,
                        Coder::Huff(b, t) => {
                            let size = t.size.read(b)?.and_then(|n| usize::try_from(n).ok()).ok_or(BAD)?;
                            b.align();
                            self.refine.read(w, h, &sym, dx, dy, &mut Mq::new(b.take(size)?), better, work)?
                        }
                    });
                }
                let (w, h) = (sym.w as i64, sym.h as i64);
                work.spend((w * h) as u64 / 8 + 16)?;
                // half of the corners are at the far end of the symbol
                let far = if self.turned { self.corner % 2 == 0 } else { self.corner >= 2 };
                let long = if self.turned { h } else { w } - 1;
                if far {
                    s += long;
                }
                let (x, y) = if self.turned { (t, s) } else { (s, t) };
                m.put(&sym, if self.corner >= 2 { x - w + 1 } else { x }, if self.corner % 2 == 0 { y - h + 1 } else { y }, self.how);
                if !far {
                    s += long;
                }
                n += 1;
                let next = match coder { Coder::Mq(mq, s) => s.next.read(mq), Coder::Huff(b, t) => t.next.read(b)? };
                let Some(next) = next else { break };
                if n >= self.count || s.abs() > 1 << 40 || next.abs() > 1 << 33 {
                    return Err(BAD);
                }
                s += next + self.apart;
            }
        }
        Ok(m)
    }
}

// ---- segments (7)

enum Part {
    Symbols(Vec<Rc<Map>>, Option<Box<Learnt>>),
    Patterns(Vec<Map>),
    Table(Table),
    Region(Map),
}

// what a dictionary hands on to the next
struct Learnt(Vec<Cx>, Vec<Cx>);

struct Head {
    number: u32,
    kind: u8,
    refers: Vec<u32>,
    len: u32,
}

fn head(b: &mut Bits) -> Result<Head> {
    let number = b.u32()?;
    let flags = b.u8()?;
    let mut count = b.bits(3)?;
    if count == 7 {
        count = b.bits(29)?;
        b.take((count as usize + 1).div_ceil(8))?;
    } else {
        b.bits(5)?;
    }
    let long = if number <= 256 { 8 } else if number <= 65536 { 16 } else { 32 };
    if count as usize > b.rest().len() {
        return Err(BAD);
    }
    let refers = (0..count).map(|_| b.bits(long)).collect::<Result<_>>()?;
    b.bits(if flags & 0x40 != 0 { 32 } else { 8 })?;
    Ok(Head { number, kind: flags & 63, refers, len: b.u32()? })
}

struct Place {
    w: usize,
    h: usize,
    x: i64,
    y: i64,
    how: u8,
}

fn place(b: &mut Bits) -> Result<Place> {
    let (w, h, x, y) = (b.u32()? as usize, b.u32()? as usize, i64::from(b.u32()? as i32), i64::from(b.u32()? as i32));
    Ok(Place { w, h, x, y, how: b.u8()? & 7 })
}

fn bits_for(n: usize) -> u32 {
    n.max(1).next_power_of_two().trailing_zeros()
}

struct Reader<'a> {
    parts: HashMap<u32, Part>,
    page: Option<Map>,
    // the page's height is not said: it grows
    grows: Option<u8>,
    most: usize,
    work: Work<'a>,
}

impl Reader<'_> {
    fn symbols(&self, h: &Head) -> Vec<Rc<Map>> {
        h.refers.iter().filter_map(|r| self.parts.get(r)).filter_map(|p| if let Part::Symbols(s, _) = p { Some(s) } else { None }).flatten().cloned().collect()
    }
    fn tables<'s>(&'s self, h: &Head) -> impl Iterator<Item = Table> + 's {
        let refers = h.refers.clone();
        refers.into_iter().filter_map(|r| if let Some(Part::Table(t)) = self.parts.get(&r) { Some(t.clone()) } else { None })
    }

    fn dictionary(&mut self, h: &Head, data: &[u8]) -> Result<Part> {
        let mut b = Bits::new(data);
        let flags = b.u16()?;
        let has = |bit: u32| flags >> bit & 1 == 1;
        let (huff, agg, template, rt) = (has(0), has(1), usize::from(flags >> 10 & 3), (flags >> 12 & 1) as u8);
        let mut brought = self.tables(h);
        let mut table = |pick: u16, own: &[usize]| match own.get(pick as usize) { Some(n) => Ok(Table::own(*n)), None => brought.next().ok_or(BAD) };
        let (th, tw, ts, ta) = if huff { (table(flags >> 2 & 3, &[4, 5])?, table(flags >> 4 & 3, &[2, 3])?, table(flags >> 6 & 1, &[1])?, table(flags >> 7 & 1, &[1])?) } else { (Table(vec![]), Table(vec![]), Table(vec![]), Table(vec![])) };
        drop(brought);
        let open = if huff { USUAL[template].to_vec() } else { Generic::read_open(&mut b, template)? };
        let refine = Refine { template: rt, again: false, open: if agg && rt == 0 { b.places()? } else { [(-1, -1); 2] } };
        let (out, new) = (b.u32()? as usize, b.u32()? as usize);
        let mut all = self.symbols(h);
        let old = all.len();
        self.work.spend(new as u64 * 64)?;
        let bits = bits_for(old + new).max(u32::from(huff));
        let generic = Generic { template, again: false, open, skip: None };
        let (mut cx, mut better) = (Generic::contexts(template), Refine::contexts(rt));
        if has(8) {
            let last = h.refers.iter().rev().find_map(|r| if let Some(Part::Symbols(_, l)) = self.parts.get(r) { Some(l) } else { None });
            if let Some(Some(l)) = last {
                if l.0.len() != cx.len() || l.1.len() != better.len() {
                    return Err(BAD);
                }
                (cx, better) = (l.0.clone(), l.1.clone());
            }
        }
        let work = &mut self.work;
        let mut mq = Mq::new(if huff { &[] } else { b.rest() });
        let (mut nh, mut nw, mut na, mut ne, mut said) = (Num::new(), Num::new(), Num::new(), Num::new(), Said::new(bits));
        let tables = Tables {
            first: Table::own(6), next: Table::own(8), strip: Table::own(11), four: [15, 15, 15, 15].map(Table::own), size: Table::own(1),
            symbols: Table(if huff && agg { (0..(old + new) as u32).map(|i| (bits, i, Of::From(i64::from(i), 0))).collect() } else { vec![] }),
        };
        let mut high = 0i64;
        while all.len() < old + new {
            work.spend(16)?;
            high += if huff { th.read(&mut b)? } else { nh.read(&mut mq) }.ok_or(BAD)?;
            let hi = usize::try_from(high).ok().filter(|h| *h < 1 << 20).ok_or(BAD)?;
            let (mut wide, mut widths) = (0i64, vec![]);
            while let Some(dw) = if huff { tw.read(&mut b)? } else { nw.read(&mut mq) } {
                work.spend(16)?;
                wide += dw;
                let w = usize::try_from(wide).ok().filter(|w| *w < 1 << 20).ok_or(BAD)?;
                if all.len() + widths.len() >= old + new {
                    return Err(BAD);
                }
                if huff && !agg {
                    widths.push(w);
                    continue;
                }
                let s = if !agg {
                    generic.read(w, hi, &mut mq, &mut cx, work)?
                } else {
                    let n = if huff { ta.read(&mut b)? } else { na.read(&mut mq) }.and_then(|n| u32::try_from(n).ok()).ok_or(BAD)?;
                    if n == 1 {
                        let mut two = [0; 2];
                        let id;
                        if huff {
                            id = b.bits(bits)? as usize;
                            for v in &mut two { *v = tables.four[2].read(&mut b)?.ok_or(BAD)?; }
                        } else {
                            id = which(&mut mq, &mut said.which, bits);
                            for (i, v) in two.iter_mut().enumerate() { *v = said.four[2 + i].read(&mut mq).ok_or(BAD)?; }
                        }
                        let from = all.get(id).ok_or(BAD)?.clone();
                        if huff {
                            let size = tables.size.read(&mut b)?.and_then(|n| usize::try_from(n).ok()).ok_or(BAD)?;
                            b.align();
                            refine.read(w, hi, &from, two[0], two[1], &mut Mq::new(b.take(size)?), &mut better, work)?
                        } else {
                            refine.read(w, hi, &from, two[0], two[1], &mut mq, &mut better, work)?
                        }
                    } else {
                        let t = Text { w, h: hi, count: n, strips: 0, bits, refined: true, refine: &refine, fill: 0, how: 0, turned: false, corner: 1, apart: 0 };
                        let mut coder = if huff { Coder::Huff(&mut b, &tables) } else { Coder::Mq(&mut mq, &mut said) };
                        t.read(&all, &mut coder, &mut better, work)?
                    }
                };
                all.push(Rc::new(s));
            }
            if huff && !agg {
                // all of one height in one picture
                let size = ts.read(&mut b)?.and_then(|n| usize::try_from(n).ok()).ok_or(BAD)?;
                b.align();
                let w: usize = widths.iter().sum();
                let strip = if size == 0 {
                    let mut m = work.map(w, hi, 0)?;
                    unpack(b.take(w.div_ceil(8) * hi)?, &mut m);
                    m
                } else {
                    mmr(b.take(size)?, w, hi, work)?.0
                };
                let mut x = 0;
                for w in widths {
                    work.spend((w * hi) as u64 + 64)?;
                    all.push(Rc::new(strip.part(x, w)));
                    x += w as i64;
                }
            }
        }
        // which of them others may use
        let (mut i, mut given, mut give, mut empty) = (0, vec![], false, 0);
        let one = Table::own(1);
        while i < all.len() {
            let n = if huff { one.read(&mut b)? } else { ne.read(&mut mq) }.and_then(|n| usize::try_from(n).ok()).filter(|n| *n <= all.len() - i).ok_or(BAD)?;
            empty = if n == 0 { empty + 1 } else { 0 };
            if empty > 4 {
                return Err(BAD);
            }
            if give {
                given.extend_from_slice(&all[i..i + n]);
            }
            i += n;
            give = !give;
        }
        if given.len() != out {
            return Err(BAD);
        }
        Ok(Part::Symbols(given, has(9).then(|| Box::new(Learnt(cx, better)))))
    }

    fn text(&mut self, h: &Head, data: &[u8]) -> Result<(Place, Map)> {
        let mut b = Bits::new(data);
        let p = place(&mut b)?;
        let flags = b.u16()?;
        let (huff, refined, rt) = (flags & 1 == 1, flags & 2 != 0, (flags >> 15) as u8);
        let more = if huff { b.u16()? } else { 0 };
        let refine = Refine { template: rt, again: false, open: if refined && rt == 0 { b.places()? } else { [(-1, -1); 2] } };
        let count = b.u32()?;
        let symbols = self.symbols(h);
        let bits = bits_for(symbols.len());
        let apart = i64::from(flags >> 10 & 31);
        let t = Text {
            w: p.w, h: p.h, count, strips: u32::from(flags >> 2 & 3), bits, refined, refine: &refine, fill: (flags >> 9 & 1) as u8, how: (flags >> 7 & 3) as u8,
            turned: flags >> 6 & 1 == 1, corner: (flags >> 4 & 3) as u8, apart: if apart > 15 { apart - 32 } else { apart },
        };
        let mut better = Refine::contexts(rt);
        let m = if huff {
            let mut brought = self.tables(h);
            let mut table = |at: u32, own: &[usize]| match own.get(usize::from(more >> at & 3)) { Some(n) => Ok(Table::own(*n)), None => brought.next().ok_or(BAD) };
            let (first, next, strip) = (table(0, &[6, 7])?, table(2, &[8, 9, 10])?, table(4, &[11, 12, 13])?);
            let four = [table(6, &[14, 15])?, table(8, &[14, 15])?, table(10, &[14, 15])?, table(12, &[14, 15])?];
            let size = if more >> 14 & 1 == 1 { brought.next().ok_or(BAD)? } else { Table::own(1) };
            drop(brought);
            let tables = Tables { first, next, strip, four, size, symbols: symbol_codes(&mut b, symbols.len())? };
            t.read(&symbols, &mut Coder::Huff(&mut b, &tables), &mut better, &mut self.work)?
        } else {
            t.read(&symbols, &mut Coder::Mq(&mut Mq::new(b.rest()), &mut Said::new(bits)), &mut better, &mut self.work)?
        };
        Ok((p, m))
    }

    fn patterns(&mut self, data: &[u8]) -> Result<Part> {
        let mut b = Bits::new(data);
        let (flags, w, h, last) = (b.u8()?, usize::from(b.u8()?), usize::from(b.u8()?), b.u32()? as usize);
        if w == 0 || h == 0 || last >= 1 << 20 {
            return Err(BAD);
        }
        let template = usize::from(flags >> 1 & 3);
        let all = if flags & 1 == 1 { mmr(b.rest(), (last + 1) * w, h, &mut self.work)?.0 } else {
            let open = [(-(w as i64), 0), (-3, -1), (2, -2), (-2, -2)][..USUAL[template].len()].to_vec();
            Generic { template, again: false, open, skip: None }.read((last + 1) * w, h, &mut Mq::new(b.rest()), &mut Generic::contexts(template), &mut self.work)?
        };
        self.work.spend((all.px.len() + 64 * last) as u64)?;
        Ok(Part::Patterns((0..=last).map(|i| all.part((i * w) as i64, w)).collect()))
    }

    fn halftone(&mut self, h: &Head, data: &[u8]) -> Result<(Place, Map)> {
        let mut b = Bits::new(data);
        let p = place(&mut b)?;
        let flags = b.u8()?;
        let (gw, gh) = (b.u32()? as usize, b.u32()? as usize);
        let (gx, gy) = (i64::from(b.u32()? as i32), i64::from(b.u32()? as i32));
        let (rx, ry) = (i64::from(b.u16()?), i64::from(b.u16()?));
        let patterns = h.refers.iter().find_map(|r| if let Some(Part::Patterns(p)) = self.parts.get(r) { Some(p) } else { None }).ok_or(BAD)?;
        let (pw, ph) = (patterns[0].w as i64, patterns[0].h as i64);
        let work = &mut self.work;
        let mut m = work.map(p.w, p.h, flags >> 7)?;
        let at = |i: usize, j: usize| ((gx + i as i64 * ry + j as i64 * rx) >> 8, (gy + i as i64 * rx - j as i64 * ry) >> 8);
        let template = usize::from(flags >> 1 & 3);
        let mut skip = None;
        if flags >> 3 & 1 == 1 {
            let mut s = work.map(gw, gh, 0)?;
            for i in 0..gh {
                for j in 0..gw {
                    let (x, y) = at(i, j);
                    s.px[i * gw + j] = u8::from(x + pw <= 0 || x >= p.w as i64 || y + ph <= 0 || y >= p.h as i64);
                }
            }
            skip = Some(s);
        }
        // how dark each place is, one bit of it after another, each told by the one before
        let mut dark = vec![0u32; { work.spend((gw as u64).saturating_mul(gh as u64).saturating_mul(4))?; gw * gh }];
        let open = [(if template <= 1 { 3 } else { 2 }, -1), (-3, -1), (2, -2), (-2, -2)][..USUAL[template].len()].to_vec();
        let g = Generic { template, again: false, open, skip: skip.as_ref() };
        let (mut mq, mut cx, mut rest) = (Mq::new(b.rest()), Generic::contexts(template), b.rest());
        for _ in 0..bits_for(patterns.len()) {
            let plane = if flags & 1 == 1 {
                let (m, r) = mmr(rest, gw, gh, work)?;
                rest = r;
                m
            } else {
                g.read(gw, gh, &mut mq, &mut cx, work)?
            };
            for (d, p) in dark.iter_mut().zip(&plane.px) {
                *d = *d << 1 | (*d & 1 ^ u32::from(*p));
            }
        }
        work.spend((dark.len() as u64).saturating_mul((pw * ph) as u64 / 8 + 1))?;
        for (n, d) in dark.iter().enumerate() {
            let (x, y) = at(n / gw, n % gw);
            m.put(&patterns[(*d as usize).min(patterns.len() - 1)], x, y, flags >> 4 & 7);
        }
        Ok((p, m))
    }

    fn generic(&mut self, data: &[u8]) -> Result<(Place, Map)> {
        let mut b = Bits::new(data);
        let p = place(&mut b)?;
        let flags = b.u8()?;
        if flags & 1 == 1 {
            let m = mmr(b.rest(), p.w, p.h, &mut self.work)?.0;
            return Ok((p, m));
        }
        let template = usize::from(flags >> 1 & 3);
        if template == 0 && flags & 16 != 0 {
            return Err(BAD);
        }
        let g = Generic { template, again: flags & 8 != 0, open: Generic::read_open(&mut b, template)?, skip: None };
        let m = g.read(p.w, p.h, &mut Mq::new(b.rest()), &mut Generic::contexts(template), &mut self.work)?;
        Ok((p, m))
    }

    fn refinement(&mut self, h: &Head, data: &[u8]) -> Result<(Place, Map)> {
        let mut b = Bits::new(data);
        let p = place(&mut b)?;
        let flags = b.u8()?;
        let refine = Refine { template: flags & 1, again: flags & 2 != 0, open: if flags & 1 == 0 { b.places()? } else { [(-1, -1); 2] } };
        let of = h.refers.iter().find_map(|r| if let Some(Part::Region(m)) = self.parts.get(r) { Some(m) } else { None });
        let (from, dx, dy) = match of { Some(m) => (m, 0, 0), None => (self.page.as_ref().ok_or(BAD)?, -p.x, -p.y) };
        let m = refine.read(p.w, p.h, from, dx, dy, &mut Mq::new(b.rest()), &mut Refine::contexts(flags & 1), &mut self.work)?;
        Ok((p, m))
    }

    fn segment(&mut self, h: &Head, data: &[u8]) -> Result<()> {
        let part = match h.kind {
            0 => self.dictionary(h, data)?,
            16 => self.patterns(data)?,
            53 => Part::Table(Table::of(&mut Bits::new(data))?),
            48 => {
                let mut b = Bits::new(data);
                let (w, high) = (b.u32()? as usize, b.u32()?);
                b.take(8)?;
                let fill = b.u8()? >> 2 & 1;
                if self.page.is_some() {
                    return Err(BAD);
                }
                self.grows = (high == u32::MAX).then_some(fill);
                self.page = Some(self.work.map(w, if high == u32::MAX { 0 } else { high as usize }, fill)?);
                return Ok(());
            }
            4 | 6 | 7 | 20 | 22 | 23 | 36 | 38 | 39 | 40 | 42 | 43 => {
                let (p, m) = match h.kind { 4..=7 => self.text(h, data)?, 20..=23 => self.halftone(h, data)?, 36..=39 => self.generic(data)?, _ => self.refinement(h, data)? };
                if h.kind % 4 != 0 {
                    let page = self.page.as_mut().ok_or(BAD)?;
                    let low = usize::try_from(p.y + p.h as i64).unwrap_or(0).min(self.most);
                    if let Some(fill) = self.grows.filter(|_| low > page.h) {
                        self.work.spend(((low - page.h) * page.w) as u64)?;
                        page.px.resize(low * page.w, fill);
                        page.h = low;
                    }
                    page.put(&m, p.x, p.y, p.how);
                    return Ok(());
                }
                Part::Region(m)
            }
            // ends, profiles and remarks
            _ => return Ok(()),
        };
        self.parts.insert(h.number, part);
        Ok(())
    }

    fn all(&mut self, data: &[u8]) -> Result<()> {
        let mut b = Bits::new(data);
        while !b.rest().is_empty() {
            let h = head(&mut b)?;
            // the end of the page or the file
            if h.kind == 49 || h.kind == 51 {
                return Ok(());
            }
            let rest = b.rest();
            let len = if h.len == u32::MAX { unsaid(rest)? } else { h.len as usize };
            // the last one can be cut short: what is there is read, and the caller told
            self.segment(&h, rest.get(..len).unwrap_or(rest))?;
            b.take(len)?;
        }
        Ok(())
    }
}

// where a generic region ends whose length is not said (7.2.7): at its own mark, with the number of rows after it
fn unsaid(data: &[u8]) -> Result<usize> {
    let end: [u8; 2] = if data.get(17).ok_or(BAD)? & 1 == 1 { [0, 0] } else { [0xff, 0xac] };
    let at = data.get(18..).and_then(|d| d.windows(2).position(|w| w == end)).ok_or(BAD)?;
    Ok(18 + at + 2 + 4)
}

// the codes of a text region's symbols, themselves in a code (7.4.3.1.7)
fn symbol_codes(b: &mut Bits, count: usize) -> Result<Table> {
    let lens: Vec<(u32, Of)> = (0..35).map(|i| Ok((b.bits(4)?, Of::From(i, 0)))).collect::<Result<_>>()?;
    let runs = Table::new(&lens);
    let mut out: Vec<u32> = vec![];
    while out.len() < count {
        let (len, n) = match runs.read(b)?.ok_or(BAD)? {
            32 => (*out.last().ok_or(BAD)?, b.bits(2)? + 3),
            33 => (0, b.bits(3)? + 3),
            34 => (0, b.bits(7)? + 11),
            l => (l as u32, 1),
        };
        out.extend((0..n).map(|_| len));
    }
    b.align();
    if out.len() != count {
        return Err(BAD);
    }
    Ok(Table::new(&out.iter().enumerate().map(|(i, l)| (*l, Of::From(i as i64, 0))).collect::<Vec<_>>()))
}

/// The page as samples of one bit, rows at whole bytes, 1 is black, of `w` by `h`; and whether something of it could not be read
pub fn decode(data: &[u8], globals: &[u8], w: usize, h: usize, pixels: u64, cancel: &Cancel) -> Result<(Vec<u8>, bool)> {
    // a page is painted a few times over at most, and a small one may bring many letters
    let left = (w as u64).saturating_mul(h as u64).saturating_mul(16).saturating_add(1 << 25).min(pixels.saturating_mul(4));
    let mut r = Reader { parts: HashMap::new(), page: None, grows: None, most: h, work: Work { left, cancel } };
    let read = r.all(globals).and_then(|()| r.all(data));
    if let Err(e @ (Error::Cancelled | Error::Limit(_))) = read {
        return Err(e);
    }
    let page = r.page.ok_or(BAD)?;
    let stride = w.div_ceil(8);
    let mut out = vec![0u8; stride * h];
    for (row, line) in page.px.chunks(page.w.max(1)).zip(out.chunks_mut(stride)) {
        for (x, p) in row.iter().take(w).enumerate() {
            line[x / 8] |= p << (7 - x % 8);
        }
    }
    Ok((out, read.is_err() || page.w < w || page.h < h))
}

#[cfg(test)]
mod tests {
    use super::*;

    // a wrong length in one of the printed tables leaves a gap or a double
    #[test]
    fn the_standards_tables_use_every_code_once() {
        for n in 1..=15 {
            let t = Table::own(n);
            assert_eq!(t.0.iter().map(|l| 1u64 << (32 - l.0)).sum::<u64>(), 1 << 32, "B.{n}");
        }
    }
}
