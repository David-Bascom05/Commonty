//! A site's QR picture read, for the one-time codes it sets up
//! (docs/design/extension.md): flat and upright, as pages draw them, never a
//! camera's. The picture is the page's, so it may be made to do harm: its size
//! is looked at first, every loop has an end that the picture does not set,
//! and what is not read to the last block is not read at all. ISO/IEC 18004:
//! versions 1 to 40, every error level, digits, letters and bytes

#![forbid(unsafe_code)]

use zeroize::Zeroizing;

/// The widest and highest picture that is looked at, in dots
pub const MOST: usize = 1024;
// corners looked at in one picture, and grids tried: a picture full of them ends here
const CORNERS: usize = 48;
const TRIES: usize = 60;

/// A picture of dark and light dots
pub struct Picture<'a> {
    wide: usize,
    high: usize,
    // a bit for each dot, the first of a byte its highest, each row from a new byte
    bits: &'a [u8],
}

impl<'a> Picture<'a> {
    /// None for one too small or too large, or whose dots are not all there
    pub fn new(wide: usize, high: usize, bits: &'a [u8]) -> Option<Picture<'a>> {
        let fits = (21..=MOST).contains(&wide) && (21..=MOST).contains(&high);
        (fits && bits.len() == wide.div_ceil(8) * high).then_some(Picture { wide, high, bits })
    }

    fn dark(&self, x: usize, y: usize) -> bool {
        x < self.wide && y < self.high && self.bits.get(y * self.wide.div_ceil(8) + x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 == 1)
    }
}

// one corner: its middle, and how wide a module is there
#[derive(Clone, Copy)]
struct Corner {
    x: f32,
    y: f32,
    module: f32,
}

/// The words in the first code of the picture that can be read
pub fn read(p: &Picture) -> Option<Zeroizing<String>> {
    // drawn dark on light, or light on dark
    [false, true].into_iter().find_map(|turned| found(&|x, y| x < p.wide && y < p.high && p.dark(x, y) != turned, p.wide, p.high))
}

fn found(dark: &dyn Fn(usize, usize) -> bool, wide: usize, high: usize) -> Option<Zeroizing<String>> {
    let c = corners(dark, wide, high);
    let mut tries = 0;
    for a in &c {
        for b in c.iter().filter(|b| b.x > a.x && (b.y - a.y).abs() <= a.module && alike(a, b)) {
            for d in c.iter().filter(|d| d.y > a.y && (d.x - a.x).abs() <= a.module && alike(a, d)) {
                let (across, down) = (b.x - a.x, d.y - a.y);
                if (across - down).abs() > (2.0 * a.module).max(2.0) {
                    continue;
                }
                for version in 1..=40 {
                    let n = 17 + 4 * version;
                    let m = across / (n - 7) as f32;
                    if (m / a.module - 1.0).abs() > 0.25 {
                        continue;
                    }
                    if tries == TRIES {
                        return None;
                    }
                    let my = down / (n - 7) as f32;
                    let at = |col: usize, row: usize| {
                        let (x, y) = (a.x + (col as f32 - 3.0) * m, a.y + (row as f32 - 3.0) * my);
                        x >= 0.0 && y >= 0.0 && dark(x as usize, y as usize)
                    };
                    if !timed(&at, n) {
                        continue;
                    }
                    tries += 1;
                    if let Some(words) = grid(&at, version) {
                        return Some(words);
                    }
                }
            }
        }
    }
    None
}

fn alike(a: &Corner, b: &Corner) -> bool {
    (a.module / b.module - 1.0).abs() <= 0.35
}

// dark, light, three dark, light, dark: how a line through a corner goes
fn ratio(r: &[usize; 5]) -> bool {
    let m = r.iter().sum::<usize>() as f32 / 7.0;
    [1.0, 1.0, 3.0, 1.0, 1.0].iter().zip(r).all(|(want, n)| (*n as f32 - want * m).abs() <= if *want > 1.0 { m } else { m * 0.6 })
}

// the five runs around a dark dot on a line, and where they begin
fn around(dark: &dyn Fn(usize) -> bool, at: usize, end: usize) -> Option<(usize, [usize; 5])> {
    let (mut r, mut lo, mut hi) = ([0usize; 5], at, at + 1);
    if !dark(at) {
        return None;
    }
    for (i, want) in [(2, true), (1, false), (0, true)] {
        while lo > 0 && dark(lo - 1) == want {
            lo -= 1;
            r[i] += 1;
        }
    }
    r[2] += 1;
    for (i, want) in [(2, true), (3, false), (4, true)] {
        while hi < end && dark(hi) == want {
            hi += 1;
            r[i] += 1;
        }
    }
    ratio(&r).then_some((lo, r))
}

fn corners(dark: &dyn Fn(usize, usize) -> bool, wide: usize, high: usize) -> Vec<Corner> {
    let mut out: Vec<Corner> = Vec::new();
    for y in 0..high {
        // the last five runs of the row, the newest last
        let (mut r, mut x, mut now) = ([0usize; 5], 0, false);
        while x < wide {
            let from = x;
            while x < wide && dark(x, y) == now {
                x += 1;
            }
            r = [r[1], r[2], r[3], r[4], x - from];
            let was = now;
            now = !now;
            if !was || r[0] == 0 || !ratio(&r) {
                continue;
            }
            let middle = x - r[4] - r[3] - r[2] / 2 - 1;
            // one that is known already
            let (cx, cy) = (middle as f32, y as f32);
            if out.iter().any(|c| (c.x - cx).abs() < 2.0 * c.module && (c.y - cy).abs() < 4.0 * c.module) {
                continue;
            }
            let Some((top, v)) = around(&|y| dark(middle, y), y, high) else { continue };
            let tall = v.iter().sum::<usize>();
            let Some((left, h)) = around(&|x| dark(x, top + tall / 2), middle, wide) else { continue };
            let broad = h.iter().sum::<usize>();
            if tall.abs_diff(broad) > 2.max(broad / 4) {
                continue;
            }
            out.push(Corner { x: left as f32 + broad as f32 / 2.0, y: top as f32 + tall as f32 / 2.0, module: broad as f32 / 7.0 });
            if out.len() == CORNERS {
                return out;
            }
        }
    }
    out
}

// the two dotted lines between the corners: right for this many modules alone
fn timed(at: &dyn Fn(usize, usize) -> bool, n: usize) -> bool {
    let right = (8..n - 8).map(|i| usize::from(at(i, 6) == (i % 2 == 0)) + usize::from(at(6, i) == (i % 2 == 0))).sum::<usize>();
    right * 10 >= (n - 16) * 2 * 9
}

// ---- the grid ----

// error-correcting bytes of a block, and blocks, by version, for L, M, Q and H
// (ISO/IEC 18004, table 9)
const EC: [[u8; 40]; 4] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
const BLOCKS: [[u8; 40]; 4] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

// where the small squares stand, across and down
fn squares(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let (many, last) = (version / 7 + 2, 4 * version + 10);
    let step = if version == 32 { 26 } else { (version * 4 + many * 2 + 1) / (many * 2 - 2) * 2 };
    std::iter::once(6).chain((0..many - 1).rev().map(|i| last - i * step)).collect()
}

// the remainder that a code word ends in (BCH), `by` its generator
fn rest(value: u32, by: u32) -> u32 {
    let (size, mut v) = (32 - by.leading_zeros(), value);
    while 32 - v.leading_zeros() >= size {
        v ^= by << (32 - v.leading_zeros() - size);
    }
    v
}

// the error level (as in EC) and the mask, from either of the two places
fn format(at: &dyn Fn(usize, usize) -> bool, n: usize) -> Option<(usize, u32)> {
    let word = |place: &dyn Fn(usize) -> (usize, usize)| (0..15).fold(0u32, |w, i| w | u32::from(at(place(i).0, place(i).1)) << i);
    let beside = word(&|i| match i {
        0..=5 => (8, i),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - i, 8),
    });
    let apart = word(&|i| if i < 8 { (n - 1 - i, 8) } else { (8, n - 15 + i) });
    let (off, f) = (0..32u32)
        .flat_map(|f| {
            let whole = (f << 10 | rest(f << 10, 0x537)) ^ 0x5412;
            [((whole ^ beside).count_ones(), f), ((whole ^ apart).count_ones(), f)]
        })
        .min()?;
    (off <= 3).then_some(([1, 0, 3, 2][(f >> 3) as usize], f & 7))
}

fn masked(mask: u32, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
    }
}

fn grid(at: &dyn Fn(usize, usize) -> bool, version: usize) -> Option<Zeroizing<String>> {
    let n = 17 + 4 * version;
    let (level, mask) = format(at, n)?;
    let small = squares(version);
    let last = small.last().copied().unwrap_or(0);
    // what is not the words': corners, dotted lines, small squares, the version
    let taken = |x: usize, y: usize| {
        (x < 9 && y < 9) || (x >= n - 8 && y < 9) || (x < 9 && y >= n - 8) || x == 6 || y == 6
            || (version >= 7 && ((x >= n - 11 && y < 6) || (y >= n - 11 && x < 6)))
            || small.iter().any(|a| x.abs_diff(*a) <= 2 && small.iter().any(|b| y.abs_diff(*b) <= 2 && !matches!((*a, *b), (6, 6)) && (*a, *b) != (6, last) && (*a, *b) != (last, 6)))
    };
    // two columns at a time from the right, up and down in turn
    let mut bytes = Zeroizing::new(Vec::with_capacity(3706));
    let (mut byte, mut bits, mut up) = (0u8, 0, true);
    for right in (1..n).rev().step_by(2).map(|r| if r <= 6 { r - 1 } else { r }) {
        for i in 0..n {
            let y = if up { n - 1 - i } else { i };
            for x in [right, right - 1] {
                if taken(x, y) {
                    continue;
                }
                byte = byte << 1 | u8::from(at(x, y) != masked(mask, x, y));
                bits += 1;
                if bits == 8 {
                    bytes.push(byte);
                    (byte, bits) = (0, 0);
                }
            }
        }
        up = !up;
    }
    let (ec, blocks) = (usize::from(EC[level][version - 1]), usize::from(BLOCKS[level][version - 1]));
    // the first blocks are a byte shorter than the others
    let (short, shorts) = ((bytes.len() / blocks).checked_sub(ec)?, blocks - bytes.len() % blocks);
    let total = bytes.len() - ec * blocks;
    let mut data = Zeroizing::new(Vec::with_capacity(total));
    for b in 0..blocks {
        let long = short + usize::from(b >= shorts);
        let of = |i: usize| match i {
            i if i < short => i * blocks + b,
            i if i < long => short * blocks + b - shorts,
            i => total + (i - long) * blocks + b,
        };
        let mut block = Zeroizing::new((0..long + ec).map(|i| bytes.get(of(i)).copied()).collect::<Option<Vec<u8>>>()?);
        mend(&mut block, ec)?;
        data.extend_from_slice(&block[..long]);
    }
    words(&data, version)
}

// ---- errors put right (Reed-Solomon over GF(256), 0x11d) ----

fn times(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut r) = (a, b, 0);
    while b > 0 {
        if b & 1 == 1 {
            r ^= a;
        }
        a = a << 1 ^ if a & 0x80 == 0 { 0 } else { 0x1d };
        b >>= 1;
    }
    r
}

fn power(a: u8, n: usize) -> u8 {
    let (mut r, mut a, mut n) = (1, a, n);
    while n > 0 {
        if n & 1 == 1 {
            r = times(r, a);
        }
        a = times(a, a);
        n >>= 1;
    }
    r
}

// 0 has none; a's 254th power is one over a
fn over(a: u8) -> u8 {
    power(a, 254)
}

// a polynomial's value at x, the lowest part first
fn value(p: &[u8], x: u8) -> u8 {
    p.iter().rev().fold(0, |v, c| times(v, x) ^ c)
}

fn off(block: &[u8], ec: usize) -> Vec<u8> {
    (0..ec).map(|i| block.iter().fold(0, |v, c| times(v, power(2, i)) ^ c)).collect()
}

// None when there are more errors than the block can put right
fn mend(block: &mut [u8], ec: usize) -> Option<()> {
    let s = off(block, ec);
    if s.iter().all(|x| *x == 0) {
        return Some(());
    }
    // Berlekamp and Massey: the polynomial whose roots say where
    let (mut c, mut b, mut l, mut m, mut last) = (vec![0u8; ec + 1], vec![0u8; ec + 1], 0, 1, 1u8);
    (c[0], b[0]) = (1, 1);
    for i in 0..ec {
        let d = (1..=l).fold(s[i], |d, j| d ^ times(c[j], s[i - j]));
        if d == 0 {
            m += 1;
            continue;
        }
        let (was, by) = (c.clone(), times(d, over(last)));
        for j in m..=ec {
            c[j] ^= times(by, b[j - m]);
        }
        if 2 * l <= i {
            (l, b, last, m) = (i + 1 - l, was, d, 1);
        } else {
            m += 1;
        }
    }
    if 2 * l > ec {
        return None;
    }
    // Forney: how much each is off by
    let sum: Vec<u8> = (0..ec).map(|i| (0..=i).fold(0, |v, j| v ^ times(s[i - j], c[j]))).collect();
    let slope: Vec<u8> = (0..ec).map(|i| if i % 2 == 0 { c[i + 1] } else { 0 }).collect();
    let (n, mut put) = (block.len(), 0);
    for (i, byte) in block.iter_mut().enumerate() {
        let x = power(2, n - 1 - i);
        let y = over(x);
        if value(&c, y) == 0 {
            *byte ^= times(x, times(value(&sum, y), over(value(&slope, y))));
            put += 1;
        }
    }
    (put == l && off(block, ec).iter().all(|x| *x == 0)).then_some(())
}

// ---- the words ----

struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn left(&self) -> usize {
        self.0.len() * 8 - self.1
    }
    fn take(&mut self, n: usize) -> Option<usize> {
        if self.left() < n {
            return None;
        }
        let v = (self.1..self.1 + n).fold(0, |v, i| v << 1 | usize::from(self.0[i / 8] >> (7 - i % 8) & 1));
        self.1 += n;
        Some(v)
    }
}

fn words(data: &[u8], version: usize) -> Option<Zeroizing<String>> {
    const SIGNS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    let of = |small: usize, middle: usize, large: usize| match version {
        1..=9 => small,
        10..=26 => middle,
        _ => large,
    };
    let (mut b, mut out) = (Bits(data, 0), Zeroizing::new(Vec::with_capacity(7089)));
    while b.left() >= 4 {
        match b.take(4)? {
            0 => break,
            1 => {
                let mut n = b.take(of(10, 12, 14))?;
                while n > 0 {
                    let (some, bits, most) = match n {
                        1 => (1, 4, 10),
                        2 => (2, 7, 100),
                        _ => (3, 10, 1000),
                    };
                    let v = b.take(bits).filter(|v| *v < most)?;
                    out.extend([v / 100, v / 10 % 10, v % 10][3 - some..].iter().map(|d| b'0' + *d as u8));
                    n -= some;
                }
            }
            2 => {
                let mut n = b.take(of(9, 11, 13))?;
                while n > 1 {
                    let v = b.take(11)?;
                    out.extend([*SIGNS.get(v / 45)?, SIGNS[v % 45]]);
                    n -= 2;
                }
                if n == 1 {
                    out.push(*SIGNS.get(b.take(6)?)?);
                }
            }
            4 => {
                for _ in 0..b.take(of(8, 16, 16))? {
                    out.push(b.take(8)? as u8);
                }
            }
            // which alphabet the bytes are of: only UTF-8, below, is taken
            7 => {
                let more = match b.take(8)? {
                    v if v < 0x80 => 0,
                    v if v < 0xc0 => 8,
                    v if v < 0xe0 => 16,
                    _ => return None,
                };
                b.take(more)?;
            }
            // parts of several pictures, Japanese signs, marks of goods
            _ => return None,
        }
    }
    std::str::from_utf8(&out).ok().filter(|s| !s.is_empty()).map(|s| Zeroizing::new(s.to_string()))
}
