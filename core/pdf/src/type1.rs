//! Type 1 font programs (Adobe's Type 1 Font Format, as a PDF's FontFile carries them): the eexec and
//! charstring encryption, the subroutines and the charstrings read and run to outlines. Bounded: calls
//! to subroutines are limited in depth, a charstring in length and steps.
use crate::glyph::Cmd;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Type1 {
    chars: HashMap<String, Vec<u8>>,
    subrs: Vec<Vec<u8>>,
    /// the font's units to an em
    scale: f64,
    /// the program's own encoding, `dup 65 /A put`
    pub encoding: HashMap<u8, String>,
}

impl Type1 {
    /// How many bytes its charstrings take
    pub(crate) fn held(&self) -> usize {
        self.chars.values().chain(&self.subrs).map(|c| c.len() + 64).sum()
    }
}

fn decrypt(data: &[u8], mut r: u16, skip: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &c in data {
        out.push(c ^ (r >> 8) as u8);
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
    }
    out.drain(..skip.min(out.len()));
    out
}

fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if n.is_empty() {
        return None;
    }
    h.get(from..)?.windows(n.len()).position(|w| w == n).map(|p| p + from)
}

// a PFB's segments laid end to end, or the data as it is
fn unwrap_pfb(d: &[u8]) -> Vec<u8> {
    if d.first() != Some(&0x80) {
        return d.to_vec();
    }
    let (mut out, mut i) = (vec![], 0);
    while i + 6 <= d.len() && d[i] == 0x80 && d[i + 1] != 3 {
        let n = u32::from_le_bytes([d[i + 2], d[i + 3], d[i + 4], d[i + 5]]) as usize;
        let end = (i + 6 + n).min(d.len());
        out.extend_from_slice(&d[i + 6..end]);
        i = end;
    }
    out
}

fn int_after(h: &[u8], key: &[u8], from: usize) -> Option<(i64, usize)> {
    let at = find(h, key, from)? + key.len();
    let mut i = at;
    while h.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
        i += 1;
    }
    let s = i;
    while h.get(i).is_some_and(|b| b.is_ascii_digit() || *b == b'-') {
        i += 1;
    }
    std::str::from_utf8(h.get(s..i)?).ok()?.parse().ok().map(|v| (v, i))
}

impl Type1 {
    pub fn parse(file: &[u8]) -> Option<Type1> {
        let d = unwrap_pfb(file);
        let e = find(&d, b"eexec", 0)?;
        let clear = &d[..e];
        let mut at = e + 5;
        while d.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
            at += 1;
        }
        let enc = d.get(at..)?;
        // hex or binary
        let binary: Vec<u8> = if enc.len() >= 4 && enc[..4].iter().all(|b| b.is_ascii_hexdigit()) {
            let hex: Vec<u8> = enc.iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
            hex.chunks(2).filter(|c| c.len() == 2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
        } else {
            enc.to_vec()
        };
        let p = decrypt(&binary, 55665, 4);
        let len_iv = int_after(&p, b"/lenIV", 0).map_or(4, |v| v.0.clamp(0, 16) as usize);
        let mut subrs: Vec<Vec<u8>> = vec![];
        if let Some((n, mut i)) = int_after(&p, b"/Subrs", 0) {
            subrs.resize(n.clamp(0, 65536) as usize, vec![]);
            // dup <i> <len> RD <bytes> NP
            while let Some(dup) = find(&p, b"dup", i) {
                // the Subrs end where the CharStrings begin
                if find(&p, b"/CharStrings", i).is_some_and(|c| c < dup) {
                    break;
                }
                let Some((idx, j)) = int_after(&p, b"dup", dup) else { break };
                let Some((len, k)) = num_at(&p, j) else { break };
                // skip " RD " or " -| "
                let mut m = k;
                while p.get(m).is_some_and(|b| b.is_ascii_whitespace()) { m += 1 }
                while p.get(m).is_some_and(|b| !b.is_ascii_whitespace()) { m += 1 }
                m += 1;
                let Some(bytes) = p.get(m..m + len.max(0) as usize) else { break };
                if let Some(slot) = subrs.get_mut(idx.max(0) as usize) {
                    *slot = decrypt(bytes, 4330, len_iv);
                }
                i = m + len as usize;
            }
        }
        let mut chars = HashMap::new();
        let cs = find(&p, b"/CharStrings", 0)?;
        let mut i = cs + 12;
        while let Some(slash) = find(&p, b"/", i) {
            let mut n = slash + 1;
            while p.get(n).is_some_and(|b| !b.is_ascii_whitespace()) { n += 1 }
            let name = String::from_utf8_lossy(&p[slash + 1..n]).into_owned();
            let Some((len, k)) = num_at(&p, n) else { i = n; continue };
            let mut m = k;
            while p.get(m).is_some_and(|b| b.is_ascii_whitespace()) { m += 1 }
            while p.get(m).is_some_and(|b| !b.is_ascii_whitespace()) { m += 1 }
            m += 1;
            let Some(bytes) = p.get(m..m + len.max(0) as usize) else { break };
            if chars.len() < 70_000 {
                chars.insert(name, decrypt(bytes, 4330, len_iv));
            }
            i = m + len as usize;
        }
        // the font's matrix and its own encoding, from the clear part
        let scale = find(clear, b"/FontMatrix", 0)
            .and_then(|m| {
                let s = std::str::from_utf8(&clear[m + 11..(m + 80).min(clear.len())]).ok()?;
                s.trim_start().trim_start_matches('[').split_whitespace().next()?.parse::<f64>().ok()
            })
            .filter(|s| *s > 0.0)
            .unwrap_or(0.001);
        let mut encoding = HashMap::new();
        let mut at = 0;
        while let Some(dup) = find(clear, b"dup ", at) {
            at = dup + 4;
            if let Some((code, j)) = num_at(clear, at) {
                let rest = &clear[j..(j + 40).min(clear.len())];
                let t = String::from_utf8_lossy(rest);
                let mut it = t.split_whitespace();
                if let (Some(name), Some("put")) = (it.next(), it.next()) {
                    if let (Some(n), true) = (name.strip_prefix('/'), (0..256).contains(&code)) {
                        encoding.insert(code as u8, n.to_string());
                    }
                }
            }
        }
        (!chars.is_empty()).then_some(Type1 { chars, subrs, scale, encoding })
    }

    pub fn has(&self, name: &str) -> bool {
        self.chars.contains_key(name)
    }

    /// The outline of a glyph by name, as em fractions
    pub fn outline(&self, name: &str) -> Option<Vec<Cmd>> {
        let mut run = Run { f: self, st: vec![], ps: vec![], x: 0.0, y: 0.0, out: vec![], open: false, flex: None, steps: 0, k: self.scale, sbx: 0.0 };
        run.go(self.chars.get(name)?, 0)?;
        if run.open {
            run.out.push(Cmd::Close);
        }
        Some(run.out)
    }
}

// a number at `at` (after white space)
fn num_at(p: &[u8], mut at: usize) -> Option<(i64, usize)> {
    while p.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
        at += 1;
    }
    let s = at;
    while p.get(at).is_some_and(|b| b.is_ascii_digit() || *b == b'-') {
        at += 1;
    }
    std::str::from_utf8(p.get(s..at)?).ok()?.parse().ok().map(|v| (v, at))
}

struct Run<'a> {
    f: &'a Type1,
    st: Vec<f64>,
    ps: Vec<f64>,
    x: f64,
    y: f64,
    out: Vec<Cmd>,
    open: bool,
    flex: Option<Vec<(f64, f64)>>,
    steps: usize,
    k: f64,
    sbx: f64,
}

impl Run<'_> {
    fn pt(&self) -> (f64, f64) {
        (self.x * self.k, self.y * self.k)
    }
    fn move_to(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        if let Some(f) = self.flex.as_mut() {
            f.push((self.x, self.y));
            return;
        }
        if self.open {
            self.out.push(Cmd::Close);
        }
        let (x, y) = self.pt();
        self.out.push(Cmd::Move(x, y));
        self.open = true;
    }
    fn line(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
        let (x, y) = self.pt();
        self.out.push(Cmd::Line(x, y));
    }
    fn curve(&mut self, d: [f64; 6]) {
        let k = self.k;
        let (x1, y1) = ((self.x + d[0]) * k, (self.y + d[1]) * k);
        let (x2, y2) = ((self.x + d[0] + d[2]) * k, (self.y + d[1] + d[3]) * k);
        self.x += d[0] + d[2] + d[4];
        self.y += d[1] + d[3] + d[5];
        let (x, y) = self.pt();
        self.out.push(Cmd::Cubic(x1, y1, x2, y2, x, y));
    }

    // runs a charstring; None ends the glyph (a bad one gives what it drew)
    fn go(&mut self, code: &[u8], depth: usize) -> Option<bool> {
        if depth > 10 {
            return None;
        }
        let mut i = 0;
        while i < code.len() {
            self.steps += 1;
            if self.steps > 100_000 {
                return None;
            }
            let b = code[i];
            i += 1;
            match b {
                32..=246 => self.st.push(b as f64 - 139.0),
                247..=250 => { self.st.push((b as f64 - 247.0) * 256.0 + *code.get(i)? as f64 + 108.0); i += 1 }
                251..=254 => { self.st.push(-(b as f64 - 251.0) * 256.0 - *code.get(i)? as f64 - 108.0); i += 1 }
                255 => { self.st.push(i32::from_be_bytes([*code.get(i)?, *code.get(i + 1)?, *code.get(i + 2)?, *code.get(i + 3)?]) as f64); i += 4 }
                1 | 3 => self.st.clear(),
                4 => { let dy = self.st.pop()?; self.st.clear(); self.move_to(0.0, dy) }
                5 => { let (dy, dx) = (self.st.pop()?, self.st.pop()?); self.st.clear(); self.line(dx, dy) }
                6 => { let dx = self.st.pop()?; self.st.clear(); self.line(dx, 0.0) }
                7 => { let dy = self.st.pop()?; self.st.clear(); self.line(0.0, dy) }
                8 => { let v = self.args::<6>()?; self.curve(v) }
                9 => { if self.open { self.out.push(Cmd::Close); self.open = false } self.st.clear() }
                10 => {
                    let n = self.st.pop()? as usize;
                    let sub = self.f.subrs.get(n)?.clone();
                    if self.go(&sub, depth + 1)? { return Some(true) }
                }
                11 => return Some(false),
                13 => { let (_wx, sbx) = (self.st.pop()?, self.st.pop()?); self.st.clear(); self.x = sbx; self.y = 0.0; self.sbx = sbx }
                14 => return Some(true),
                21 => { let (dy, dx) = (self.st.pop()?, self.st.pop()?); self.st.clear(); self.move_to(dx, dy) }
                22 => { let dx = self.st.pop()?; self.st.clear(); self.move_to(dx, 0.0) }
                30 => { let [dy1, dx2, dy2, dx3] = self.args::<4>()?; self.curve([0.0, dy1, dx2, dy2, dx3, 0.0]) }
                31 => { let [dx1, dx2, dy2, dy3] = self.args::<4>()?; self.curve([dx1, 0.0, dx2, dy2, 0.0, dy3]) }
                12 => {
                    let e = *code.get(i)?;
                    i += 1;
                    match e {
                        0..=2 => self.st.clear(),
                        6 => {
                            // seac: asb adx ady bchar achar
                            let [asb, adx, ady, bchar, achar] = self.args::<5>()?;
                            let name = |c: f64| crate::encoding::decode(crate::encoding::Base::Standard, c as u8).and_then(crate::encoding::glyph_name);
                            let (bn, an) = (name(bchar)?, name(achar)?);
                            let (sbx, k) = (self.sbx, self.k);
                            let mut base = Run { f: self.f, st: vec![], ps: vec![], x: 0.0, y: 0.0, out: vec![], open: false, flex: None, steps: 0, k, sbx: 0.0 };
                            base.go(self.f.chars.get(bn)?, depth + 1)?;
                            if base.open { base.out.push(Cmd::Close) }
                            let mut acc = Run { f: self.f, st: vec![], ps: vec![], x: 0.0, y: 0.0, out: vec![], open: false, flex: None, steps: 0, k, sbx: 0.0 };
                            acc.go(self.f.chars.get(an)?, depth + 1)?;
                            if acc.open { acc.out.push(Cmd::Close) }
                            // the accent moves by its offset from the base's origin, less its own left side bearing
                            let (ox, oy) = ((sbx - asb + adx) * k, ady * k);
                            self.out.extend(base.out);
                            self.out.extend(acc.out.into_iter().map(|c| match c {
                                Cmd::Move(x, y) => Cmd::Move(x + ox, y + oy),
                                Cmd::Line(x, y) => Cmd::Line(x + ox, y + oy),
                                Cmd::Quad(a, b, x, y) => Cmd::Quad(a + ox, b + oy, x + ox, y + oy),
                                Cmd::Cubic(a, b, c2, d, x, y) => Cmd::Cubic(a + ox, b + oy, c2 + ox, d + oy, x + ox, y + oy),
                                Cmd::Close => Cmd::Close,
                            }));
                            self.open = false;
                            return Some(true);
                        }
                        7 => { let (dy, dx, _wy, _wx) = (self.st.pop()?, self.st.pop()?, self.st.pop()?, self.st.pop()?); self.st.clear(); self.x = dx; self.y = dy; self.sbx = dx }
                        12 => { let (b, a) = (self.st.pop()?, self.st.pop()?); self.st.push(if b != 0.0 { a / b } else { 0.0 }) }
                        16 => {
                            let n = self.st.pop()? as i64;
                            let argc = self.st.pop()?.max(0.0) as usize;
                            let mut args = vec![];
                            for _ in 0..argc.min(self.st.len()) { args.push(self.st.pop()?) }
                            match n {
                                1 => self.flex = Some(vec![]),
                                2 => {}
                                0 => {
                                    let pts = self.flex.take()?;
                                    if pts.len() >= 7 {
                                        let k = self.k;
                                        let q = |p: (f64, f64)| (p.0 * k, p.1 * k);
                                        let (a, b, c, d, e, f) = (q(pts[1]), q(pts[2]), q(pts[3]), q(pts[4]), q(pts[5]), q(pts[6]));
                                        self.out.push(Cmd::Cubic(a.0, a.1, b.0, b.1, c.0, c.1));
                                        self.out.push(Cmd::Cubic(d.0, d.1, e.0, e.1, f.0, f.1));
                                    }
                                    // the point the flex ends at: x then y, popped in that order
                                    self.ps.push(args.first().copied().unwrap_or(self.y));
                                    self.ps.push(args.get(1).copied().unwrap_or(self.x));
                                }
                                _ => { for a in args.into_iter().rev() { self.ps.push(a) } }
                            }
                        }
                        17 => { let v = self.ps.pop().unwrap_or(0.0); self.st.push(v) }
                        33 => { let (y, x) = (self.st.pop()?, self.st.pop()?); self.st.clear(); self.x = x; self.y = y }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        Some(false)
    }

    fn args<const N: usize>(&mut self) -> Option<[f64; N]> {
        if self.st.len() < N {
            return None;
        }
        let mut a = [0.0; N];
        let at = self.st.len() - N;
        a.copy_from_slice(&self.st[at..]);
        self.st.clear();
        Some(a)
    }
}
