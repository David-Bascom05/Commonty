//! Reading a TFLite file (MediaPipe's models) as what it is: data from
//! anywhere. It is a FlatBuffer: tables that point at one another, walked by
//! hand, every place held against the bytes that are there. What comes out is
//! a `Graph` in ONNX's words; whether its steps fit together is `net::Net`'s
//! to check, as for any other file.
//! TFLite has a picture's channels last and the runner has them first. A value
//! is turned where a step needs it the other way, and both are then there
//! under their own names: `t5` as the file has it, `t5/c` channels first.
//! Written from the format's schema and the operations' documentation
//! (TensorFlow, Apache-2.0); no code of theirs is in it.
use crate::graph::{count, Attribute, Graph, Node, Numbers, Tensor};
use std::collections::BTreeSet;

/// The largest file read, and the most steps, values and numbers in one
pub const MOST_BYTES: usize = 1 << 28;
const MOST_TABLES: usize = 8192;
const MOST_NUMBERS: usize = 1 << 26;

const SHORT: &str = "the model file ends in the middle";
const WRONG: &str = "not a model file Commonty can read";

type Said<T> = Result<T, String>;

fn wrong<T>(what: &str) -> Said<T> {
    Err(format!("{WRONG}: {what}"))
}

/// A table in the file: the bytes, and where in them it is
#[derive(Clone, Copy)]
struct Table<'a> {
    b: &'a [u8],
    at: usize,
}

fn four(b: &[u8], at: usize) -> Said<u32> {
    at.checked_add(4).and_then(|e| b.get(at..e)).and_then(|s| s.try_into().ok()).map(u32::from_le_bytes).ok_or_else(|| SHORT.into())
}
fn two(b: &[u8], at: usize) -> Said<u16> {
    at.checked_add(2).and_then(|e| b.get(at..e)).and_then(|s| s.try_into().ok()).map(u16::from_le_bytes).ok_or_else(|| SHORT.into())
}
// where the offset at `at` points
fn to(b: &[u8], at: usize) -> Said<usize> {
    at.checked_add(four(b, at)? as usize).ok_or_else(|| SHORT.into())
}

impl<'a> Table<'a> {
    // where field `n` lies, if the file has it
    fn field(&self, n: usize) -> Said<Option<usize>> {
        let back = i64::from(four(self.b, self.at)? as i32);
        let Ok(list) = usize::try_from(self.at as i64 - back) else { return Err(SHORT.into()) };
        let slot = 4 + 2 * n;
        if slot + 2 > two(self.b, list)? as usize {
            return Ok(None);
        }
        let off = two(self.b, list.saturating_add(slot))? as usize;
        Ok((off != 0).then_some(self.at.saturating_add(off)))
    }
    fn whole(&self, n: usize, otherwise: i32) -> Said<i32> {
        self.field(n)?.map_or(Ok(otherwise), |p| Ok(four(self.b, p)? as i32))
    }
    fn byte(&self, n: usize, otherwise: u8) -> Said<u8> {
        self.field(n)?.map_or(Ok(otherwise), |p| self.b.get(p).copied().ok_or_else(|| SHORT.into()))
    }
    fn table(&self, n: usize) -> Said<Option<Table<'a>>> {
        self.field(n)?.map(|p| Ok(Table { b: self.b, at: to(self.b, p)? })).transpose()
    }
    // a list's bytes, `size` to each of its members
    fn list(&self, n: usize, size: usize) -> Said<&'a [u8]> {
        let Some(t) = self.table(n)? else { return Ok(&[]) };
        let len = four(self.b, t.at)? as usize;
        let from = t.at + 4;
        len.checked_mul(size).and_then(|l| from.checked_add(l)).and_then(|e| self.b.get(from..e)).ok_or_else(|| SHORT.into())
    }
    fn wholes(&self, n: usize) -> Said<Vec<i32>> {
        Ok(wholes(self.list(n, 4)?))
    }
    fn tables(&self, n: usize) -> Said<Vec<Table<'a>>> {
        let many = self.list(n, 4)?.len() / 4;
        if many > MOST_TABLES {
            return wrong("too much in it");
        }
        let Some(t) = self.table(n)? else { return Ok(Vec::new()) };
        (0..many).map(|i| Ok(Table { b: self.b, at: to(self.b, t.at + 4 + 4 * i)? })).collect()
    }
}

fn wholes(b: &[u8]) -> Vec<i32> {
    b.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect()
}
fn halves(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<2>().0.iter().map(|c| crate::onnx::half(u16::from_le_bytes(*c))).collect()
}

// A weight with its noughts left out: where the numbers go. Only its last
// dimension may be thinned.
fn filled(t: &Table, shape: &[usize], there: &[f32]) -> Said<Vec<f32>> {
    const HOW: &str = "a weight thinned another way";
    let Some(s) = t.table(6)? else { return wrong(HOW) };
    let (order, dims) = (s.wholes(0)?, s.tables(2)?);
    if !order.iter().map(|o| *o as usize).eq(0..shape.len()) || dims.len() != shape.len() || !s.wholes(1)?.is_empty() {
        return wrong(HOW);
    }
    let Some((last, before)) = dims.split_last() else { return wrong(HOW) };
    for d in before {
        if d.byte(0, 0)? != 0 {
            return wrong(HOW);
        }
    }
    let list = |kind: usize, at: usize| -> Said<Vec<usize>> {
        let Some(v) = last.table(at)? else { return wrong(HOW) };
        Ok(match last.byte(kind, 0)? {
            1 => v.wholes(0)?.into_iter().map(|x| x as usize).collect(),
            2 => v.list(0, 2)?.as_chunks::<2>().0.iter().map(|c| usize::from(u16::from_le_bytes(*c))).collect(),
            3 => v.list(0, 1)?.iter().map(|x| usize::from(*x)).collect(),
            _ => return wrong(HOW),
        })
    };
    let (ends, places) = (list(2, 3)?, list(4, 5)?);
    let (wide, all) = (shape.last().copied().unwrap_or(0), count(shape).unwrap_or(0));
    if last.byte(0, 0)? != 1 || wide == 0 || ends.len() != all / wide + 1 || there.len() != places.len() || ends.last() != Some(&places.len()) {
        return wrong(HOW);
    }
    let mut out = vec![0.0; all];
    for (row, w) in out.chunks_exact_mut(wide).zip(ends.windows(2)) {
        let Some(these) = places.get(w[0]..w[1]) else { return wrong(HOW) };
        for (p, v) in these.iter().zip(&there[w[0]..w[1]]) {
            *row.get_mut(*p).ok_or(SHORT)? = *v;
        }
    }
    Ok(out)
}

/// What is put in front of a picture's side and behind it for "same": as
/// many places come out as `size` has steps, the odd one behind
fn round(size: usize, kernel: usize, stride: usize, apart: usize) -> (i64, i64) {
    let (size, kernel, stride, apart) = (size as i64, kernel as i64, stride.max(1) as i64, apart as i64);
    let all = (((size + stride - 1) / stride - 1) * stride + (kernel - 1) * apart + 1 - size).max(0);
    (all / 2, all - all / 2)
}

const FIRST: [usize; 4] = [0, 3, 1, 2];
const LAST: [usize; 4] = [0, 2, 3, 1];

// a weight's dimensions in another order
fn turned(shape: &[usize; 4], v: &[f32], order: [usize; 4]) -> Tensor {
    let step = [shape[1] * shape[2] * shape[3], shape[2] * shape[3], shape[3], 1];
    let to = order.map(|d| shape[d]);
    let by = order.map(|d| step[d]);
    let mut out = Vec::with_capacity(v.len());
    for a in 0..to[0] {
        for b in 0..to[1] {
            for c in 0..to[2] {
                out.extend((0..to[3]).map(|d| v[a * by[0] + b * by[1] + c * by[2] + d * by[3]]));
            }
        }
    }
    Tensor { shape: to.to_vec(), numbers: Numbers::Real(out) }
}

enum Fixed {
    Real(Vec<f32>),
    Whole(Vec<i32>),
}

struct Reading {
    graph: Graph,
    shapes: Vec<Vec<usize>>,
    fixed: Vec<Option<Fixed>>,
    // the names that stand for something by now
    there: BTreeSet<String>,
    extra: usize,
}

fn wholly(v: &[usize]) -> Attribute {
    Attribute::Wholes(v.iter().map(|d| *d as i64).collect())
}

impl Reading {
    fn node(&mut self, op: &str, from: Vec<String>, to: String, said: Vec<(&str, Attribute)>) {
        self.there.insert(to.clone());
        self.graph.nodes.push(Node { op: op.into(), from, to: vec![to], attributes: said.into_iter().map(|(k, v)| (k.into(), v)).collect() });
    }

    fn give(&mut self, t: Tensor) -> String {
        self.extra += 1;
        let name = format!("g{}", self.extra);
        self.graph.given.insert(name.clone(), t);
        name
    }

    fn give_wholes(&mut self, v: Vec<i64>) -> String {
        self.give(Tensor { shape: vec![v.len()], numbers: Numbers::Whole(v) })
    }

    fn four(&self, t: usize) -> Said<[usize; 4]> {
        self.shapes[t].as_slice().try_into().or_else(|_| wrong("a picture without four sides"))
    }

    fn reals(&self, t: usize) -> Option<&[f32]> {
        match &self.fixed[t] {
            Some(Fixed::Real(v)) => Some(v),
            _ => None,
        }
    }

    fn wholes(&self, t: usize) -> Said<&[i32]> {
        match &self.fixed[t] {
            Some(Fixed::Whole(v)) => Ok(v),
            _ => wrong("a step lacks something"),
        }
    }

    // a value as the file has it
    fn plain(&mut self, t: usize) -> Said<String> {
        let (name, other) = (format!("t{t}"), format!("t{t}/c"));
        if self.there.contains(&name) {
            return Ok(name);
        }
        if self.there.contains(&other) {
            self.node("Transpose", vec![other], name.clone(), vec![("perm", wholly(&LAST))]);
            return Ok(name);
        }
        let Some(v) = self.reals(t) else { return wrong("a step before what it needs") };
        let given = Tensor { shape: self.shapes[t].clone(), numbers: Numbers::Real(v.to_vec()) };
        self.graph.given.insert(name.clone(), given);
        self.there.insert(name.clone());
        Ok(name)
    }

    // and with its channels first
    fn first(&mut self, t: usize) -> Said<String> {
        let name = format!("t{t}/c");
        if !self.there.contains(&name) {
            self.four(t)?;
            let plain = self.plain(t)?;
            self.node("Transpose", vec![plain], name.clone(), vec![("perm", wholly(&FIRST))]);
        }
        Ok(name)
    }

    // what a step makes, and what it does to it last
    fn ends(&mut self, act: u8, out: usize, turned: bool, op: &str, from: Vec<String>, said: Vec<(&str, Attribute)>) -> Said<()> {
        let name = format!("t{out}{}", if turned { "/c" } else { "" });
        if act == 0 {
            self.node(op, from, name, said);
            return Ok(());
        }
        let before = format!("{name}/before");
        self.node(op, from, before.clone(), said);
        self.last(act, before, name)
    }

    fn last(&mut self, act: u8, from: String, to: String) -> Said<()> {
        match act {
            1 => self.node("Relu", vec![from], to, vec![]),
            3 => self.node("Clip", vec![from], to, vec![("min", Attribute::Real(0.0)), ("max", Attribute::Real(6.0))]),
            _ => return wrong("a step that ends in a way not known"),
        }
        Ok(())
    }

    fn step(&mut self, op: i32, said: Option<Table>, from: &[usize], out: usize) -> Said<()> {
        let whole = |f: usize, d: i32| said.map_or(Ok(d), |o| o.whole(f, d));
        let byte = |f: usize| said.map_or(Ok(0), |o| o.byte(f, 0));
        let size = |f: usize| match usize::try_from(whole(f, 1)?) {
            Ok(v) if (1..=64).contains(&v) => Ok(v),
            _ => wrong("a step of a size it may not have"),
        };
        let pair = |a: usize, b: usize| wholly(&[a, b]);
        let pads = |h: (i64, i64), w: (i64, i64)| Attribute::Wholes(vec![h.0, w.0, h.1, w.1]);
        let Some(&x) = from.first() else { return wrong("a step on nothing") };
        let many = |n: usize| if from.len() == n { Ok(()) } else { wrong("a step lacks something") };
        match op {
            // convolutions: of all channels, and of each by itself
            3 | 4 => {
                let alone = op == 4;
                let (k, s) = (self.four(*from.get(1).ok_or(SHORT)?)?, self.four(x)?);
                let (across, down) = (size(1)?, size(2)?);
                let (da, dd) = if alone { (size(5)?, size(6)?) } else { (size(4)?, size(5)?) };
                let Some(v) = self.reals(from[1]) else { return wrong("a weight that is not in the file") };
                let kernel = turned(&k, v, if alone { [3, 0, 1, 2] } else { FIRST });
                let mut names = vec![self.first(x)?, self.give(kernel)];
                if let Some(b) = from.get(2) {
                    names.push(self.plain(*b)?);
                }
                let (h, w) = if byte(0)? == 0 { (round(s[1], k[1], down, dd), round(s[2], k[2], across, da)) } else { ((0, 0), (0, 0)) };
                let group = if alone { k[3] } else { 1 };
                self.ends(byte(if alone { 4 } else { 3 })?, out, true, "Conv", names, vec![
                    ("strides", pair(down, across)), ("dilations", pair(dd, da)), ("pads", pads(h, w)), ("group", Attribute::Whole(group as i64)),
                ])
            }
            // its size, its kernel, the picture
            67 => {
                let (&k, &x) = from.get(1).zip(from.get(2)).ok_or(SHORT)?;
                let (shape, s, to) = (self.four(k)?, self.four(x)?, self.four(out)?);
                let (across, down) = (size(1)?, size(2)?);
                if [to[1], to[2]] != [s[1] * down, s[2] * across] {
                    return wrong("sizes that do not add up");
                }
                let Some(v) = self.reals(k) else { return wrong("a weight that is not in the file") };
                let kernel = turned(&shape, v, [3, 0, 1, 2]);
                let mut names = vec![self.first(x)?, self.give(kernel)];
                if let Some(b) = from.get(3) {
                    names.push(self.plain(*b)?);
                }
                self.ends(byte(3)?, out, true, "ConvTranspose", names, vec![("strides", pair(down, across))])
            }
            17 => {
                let s = self.four(x)?;
                let (across, down, kw, kh) = (size(1)?, size(2)?, size(3)?, size(4)?);
                let (h, w) = if byte(0)? == 0 { (round(s[1], kh, down, 1), round(s[2], kw, across, 1)) } else { ((0, 0), (0, 0)) };
                let x = self.first(x)?;
                self.ends(byte(5)?, out, true, "MaxPool", vec![x], vec![("kernel_shape", pair(kh, kw)), ("strides", pair(down, across)), ("pads", pads(h, w))])
            }
            0 | 18 => {
                many(2)?;
                // a number for each channel goes with the channels first
                let (a, b) = (from[0], from[1]);
                let each = |t: usize| self.reals(t).is_some() && self.shapes[t].len() < 4;
                let turned = self.shapes[out].len() == 4 && ([a, b].iter().any(|t| self.there.contains(&format!("t{t}/c"))) || each(a) || each(b));
                let mut names = Vec::new();
                for t in [a, b] {
                    names.push(if !turned {
                        self.plain(t)?
                    } else if self.shapes[t].len() == 4 {
                        self.first(t)?
                    } else {
                        let all = count(&self.shapes[t]).unwrap_or(0);
                        let Some(v) = self.reals(t).filter(|_| self.shapes[t].last().is_none_or(|l| *l == all)) else { return wrong("shapes that do not go together") };
                        let v = v.to_vec();
                        self.give(Tensor { shape: if all == 1 { vec![1] } else { vec![all, 1, 1] }, numbers: Numbers::Real(v) })
                    });
                }
                self.ends(byte(0)?, out, turned, if op == 0 { "Add" } else { "Mul" }, names, vec![])
            }
            14 | 19 | 21 => {
                many(1)?;
                let turned = self.there.contains(&format!("t{x}/c"));
                let (x, name) = (if turned { self.first(x)? } else { self.plain(x)? }, format!("t{out}{}", if turned { "/c" } else { "" }));
                match op {
                    14 => self.node("Sigmoid", vec![x], name, vec![]),
                    _ => self.last(if op == 19 { 1 } else { 3 }, x, name)?,
                }
                Ok(())
            }
            25 => {
                if said.map_or(Ok(1.0), |o| Ok::<_, String>(f32::from_bits(o.whole(0, 0)? as u32)))? != 1.0 {
                    return wrong("a step that ends in a way not known");
                }
                let x = self.plain(x)?;
                self.node("Softmax", vec![x], format!("t{out}"), vec![("axis", Attribute::Whole(-1))]);
                Ok(())
            }
            54 => {
                many(2)?;
                let all = count(&self.shapes[from[1]]).unwrap_or(0);
                let Some(v) = self.reals(from[1]).filter(|_| self.shapes[from[1]].last() == Some(&all)) else { return wrong("a weight that is not in the file") };
                let slope = Tensor { shape: vec![all, 1, 1], numbers: Numbers::Real(v.to_vec()) };
                let names = vec![self.first(x)?, self.give(slope)];
                self.node("PRelu", names, format!("t{out}/c"), vec![]);
                Ok(())
            }
            22 => {
                let to = self.shapes[out].iter().map(|d| *d as i64).collect();
                let names = vec![self.plain(x)?, self.give_wholes(to)];
                self.node("Reshape", names, format!("t{out}"), vec![]);
                Ok(())
            }
            34 => {
                many(2)?;
                self.four(x)?;
                let by: [i32; 8] = self.wholes(from[1])?.try_into().or_else(|_| wrong("sizes that do not add up"))?;
                let by = FIRST.map(|d| [by[2 * d], by[2 * d + 1]].map(i64::from));
                let pads = by.iter().map(|p| p[0]).chain(by.iter().map(|p| p[1])).collect();
                let names = vec![self.first(x)?, self.give_wholes(pads)];
                self.node("Pad", names, format!("t{out}/c"), vec![("mode", Attribute::Text("constant".into()))]);
                Ok(())
            }
            2 => {
                let rank = self.shapes[out].len();
                let axis = whole(0, 0)?;
                let axis = usize::try_from(if axis < 0 { axis + rank as i32 } else { axis }).ok().filter(|a| *a < rank);
                let (Some(axis), 0) = (axis, byte(1)?) else { return wrong("a step of a size it may not have") };
                let turned = rank == 4 && from.iter().all(|t| self.there.contains(&format!("t{t}/c")));
                let names = from.iter().map(|t| if turned { self.first(*t) } else { self.plain(*t) }).collect::<Said<Vec<_>>>()?;
                let axis = if turned { FIRST.iter().position(|d| *d == axis).unwrap_or(0) } else { axis };
                self.node("Concat", names, format!("t{out}{}", if turned { "/c" } else { "" }), vec![("axis", Attribute::Whole(axis as i64))]);
                Ok(())
            }
            39 => {
                many(2)?;
                let perm = self.wholes(from[1])?.iter().map(|d| i64::from(*d)).collect();
                let x = self.plain(x)?;
                self.node("Transpose", vec![x], format!("t{out}"), vec![("perm", Attribute::Wholes(perm))]);
                Ok(())
            }
            74 => {
                many(2)?;
                if byte(0)? != 1 {
                    return wrong("a sum that loses a dimension");
                }
                let over = self.wholes(from[1])?.iter().map(|d| i64::from(*d)).collect();
                let names = vec![self.plain(x)?, self.give_wholes(over)];
                self.node("ReduceSum", names, format!("t{out}"), vec![("keepdims", Attribute::Whole(1))]);
                Ok(())
            }
            // resized smoothly, and by the nearest
            23 | 97 => {
                let (s, to) = (self.four(x)?, self.four(out)?);
                let (corners, by_half) = if op == 23 { (byte(2)?, byte(3)?) } else { (byte(0)?, byte(1)?) };
                // (by whole numbers each way of counting the nearest is the same)
                if corners != 0 || (op == 23 && by_half == 0) {
                    return wrong("a picture resized another way");
                }
                let size = FIRST.map(|d| if d == 0 || d == 3 { s[d] } else { to[d] } as i64).to_vec();
                let names = vec![self.first(x)?, String::new(), String::new(), self.give_wholes(size)];
                let text = |t: &str| Attribute::Text(t.into());
                let said = if op == 23 { vec![("mode", text("linear"))] } else { vec![("mode", text("nearest")), ("nearest_mode", text("round_prefer_floor"))] };
                self.node("Resize", names, format!("t{out}/c"), [said, vec![("coordinate_transformation_mode", text("half_pixel"))]].concat());
                Ok(())
            }
            5 => {
                let x = self.first(x)?;
                self.node("DepthToSpace", vec![x], format!("t{out}/c"), vec![("blocksize", Attribute::Whole(i64::from(whole(0, 1)?))), ("mode", Attribute::Text("DCR".into()))]);
                Ok(())
            }
            _ => wrong(&format!("its step {op} is not known")),
        }
    }
}

/// A network from the bytes of its file. Its input and its outputs are as the
/// file has them, a picture's channels last.
pub fn read(b: &[u8]) -> Result<Graph, String> {
    if b.len() > MOST_BYTES || b.get(4..8) != Some(b"TFL3") {
        return Err(WRONG.into());
    }
    let model = Table { b, at: to(b, 0)? };
    let (codes, graphs, kept) = (model.tables(1)?, model.tables(2)?, model.tables(4)?);
    let [graph] = graphs[..] else { return wrong("more than one network") };
    let tensors = graph.tables(0)?;
    let mut r = Reading { graph: Graph::default(), shapes: Vec::new(), fixed: Vec::new(), there: BTreeSet::new(), extra: 0 };
    let mut all = 0;
    for t in &tensors {
        let shape = t.wholes(0)?.into_iter().map(|d| usize::try_from(d).or_else(|_| wrong("a shape it may not have"))).collect::<Said<Vec<_>>>()?;
        let n = count(&shape).filter(|n| (1..=MOST_NUMBERS).contains(n) && shape.len() <= 4).ok_or(WRONG)?;
        let data = kept.get(t.whole(2, 0)? as usize).ok_or(WRONG)?.list(0, 1)?;
        let fixed = if data.is_empty() {
            None
        } else {
            all += n;
            if all > MOST_NUMBERS {
                return wrong("too much in it");
            }
            let thin = t.field(6)?.is_some();
            let v = match t.byte(1, 0)? {
                0 if data.len().is_multiple_of(4) => Fixed::Real(data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()),
                1 if data.len().is_multiple_of(2) => Fixed::Real(halves(data)),
                2 if data.len() == n * 4 => Fixed::Whole(wholes(data)),
                _ => return wrong("numbers of a kind it may not have"),
            };
            Some(match v {
                Fixed::Real(v) if thin => Fixed::Real(filled(t, &shape, &v)?),
                v => v,
            })
        };
        if matches!(&fixed, Some(Fixed::Real(v)) if v.len() != n || v.iter().any(|v| !v.is_finite())) {
            return wrong("a weight that does not add up");
        }
        r.shapes.push(shape);
        r.fixed.push(fixed);
    }
    let place = |i: i32| usize::try_from(i).ok().filter(|i| *i < tensors.len()).ok_or_else(|| format!("{WRONG}: a step on nothing"));
    let [input] = graph.wholes(1)?[..] else { return wrong("more than one input") };
    let input = place(input)?;
    r.there.insert(format!("t{input}"));
    r.graph.inputs.push((format!("t{input}"), r.shapes[input].iter().map(|d| Some(*d)).collect()));
    for op in graph.tables(3)? {
        let code = codes.get(op.whole(0, 0)? as usize).ok_or(WRONG)?;
        let n = code.whole(3, 0)?.max(i32::from(code.byte(0, 0)?));
        // one it may have and does not is -1
        let from = op.wholes(1)?.into_iter().filter(|i| *i != -1).map(place).collect::<Said<Vec<_>>>()?;
        let [out] = op.wholes(2)?[..] else { return wrong("a step that makes several things") };
        let out = place(out)?;
        if r.fixed[out].is_some() || r.there.contains(&format!("t{out}")) || r.there.contains(&format!("t{out}/c")) {
            return wrong("a value made twice");
        }
        // a weight kept small in the file, or thinned, is whole here already
        if n == 6 || n == 124 {
            let [x] = from[..] else { return wrong("a step lacks something") };
            if r.shapes[x] != r.shapes[out] || r.reals(x).is_none() {
                return wrong("a weight that does not add up");
            }
            r.fixed[out] = r.fixed[x].take();
            continue;
        }
        r.step(n, op.table(4)?, &from, out)?;
    }
    for o in graph.wholes(2)? {
        let name = r.plain(place(o)?)?;
        r.graph.outputs.push(name);
    }
    Ok(r.graph)
}
