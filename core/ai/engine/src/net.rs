//! A plain network that looks at pictures (docs/design/photos.md, People),
//! computed by ggml on the processor. Whatever file it was read from is
//! data of a hostile kind: every step is held here to what it takes and
//! makes before ggml sees it, what it would need is bounded before any room
//! is made, and a step that is not listed is refused. It is run in the
//! models' own process all the same.
use crate::graph::{count, Attribute, Graph, Node, Numbers, Tensor};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// The most numbers made between the first step and the last, and the most multiplications
const MOST_MADE: usize = 1 << 29;
const MOST_WORK: u64 = 200_000_000_000;
const MOST_SIDE: usize = 1 << 24;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

macro_rules! native {
    ($(fn $name:ident($($arg:ident: $of:ty),* $(,)?) $(-> $back:ty)?;)*) => {
        #[cfg(commonty_nets)]
        unsafe extern "C" {
            $(fn $name($($arg: $of),*) $(-> $back)?;)*
        }
        $(#[cfg(not(commonty_nets))]
        unsafe fn $name($(_: $of),*) $(-> $back)? {
            unreachable!("this device has no engine")
        })*
    };
}
pub(crate) use native;

native! {
    fn ce_net_open(threads: c_int, stop: *const c_void) -> *mut Raw;
    fn ce_net_begin(n: *mut Raw, things: c_int) -> c_int;
    fn ce_net_close(n: *mut Raw);
    fn ce_net_weight(n: *mut Raw, data: *const f32, ne: *const i64, by: *const f32, parts: i64) -> c_int;
    fn ce_net_input(n: *mut Raw, ne: *const i64) -> c_int;
    fn ce_net_step(n: *mut Raw, op: c_int, from: *const c_int, count: c_int, p: *const i64) -> c_int;
    fn ce_net_ready(n: *mut Raw, out: *const c_int, count: c_int) -> c_int;
    fn ce_net_run(n: *mut Raw, input: *const f32) -> c_int;
    fn ce_net_size(n: *mut Raw, i: c_int) -> i64;
    fn ce_net_read(n: *mut Raw, i: c_int, to: *mut f32);
}

/// The steps of `native/shim_net.cpp`, in its order
#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Conv,
    Each,
    Prelu,
    Scale,
    Add,
    Mul,
    Relu,
    Sigmoid,
    Pool,
    Nearest,
    Pad,
    Norm,
    Concat,
    Shape,
    Turn,
    Full,
    Softmax,
    Smooth,
    Clip,
    Depth,
    Sum,
    Less,
    Over,
    Square,
    Root,
    Gelu,
    Part,
    Middle,
}

/// Which of what was made, and its shape as ONNX writes it
#[derive(Debug, Clone)]
struct Made {
    at: usize,
    shape: Vec<usize>,
}

#[derive(Debug, Clone)]
enum Value<'a> {
    Made(Made),
    Given(&'a Tensor),
    /// whole numbers worked out while reading: shapes, mostly
    Whole(Vec<i64>),
}

#[derive(Debug)]
enum Thing<'a> {
    Input([i64; 4]),
    /// The file's own numbers where they are as the engine wants them, since a large model is not to be in memory once
    /// more; `by`: one number for each of as many equal parts, which the engine puts in. (None at all where the engine
    /// has them already)
    Weight { ne: [i64; 4], numbers: Cow<'a, [f32]>, by: Vec<f32> },
    Step { op: Op, from: Vec<usize>, p: [i64; 8] },
}

/// What is to be built: checked, and not yet anything of ggml's
#[derive(Debug, Default)]
struct Plan<'a> {
    things: Vec<Thing<'a>>,
    made: usize,
    work: u64,
    /// the weights are in the engine, from a picture of another size: only the steps are wanted
    again: bool,
}

type Said<T> = Result<T, String>;

fn bad<T>(node: &Node, why: &str) -> Said<T> {
    Err(format!("the model has a step Commonty can't do ({}: {why})", node.op.chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect::<String>()))
}

/// ggml's shape: the fastest dimension first, four of them. Of a longer one, those of one are left out (`holds`)
fn ne(shape: &[usize]) -> [i64; 4] {
    let mut n = [1; 4];
    let long = shape.len() > 4;
    for (to, d) in n.iter_mut().zip(shape.iter().rev().filter(|d| !long || **d != 1)) {
        *to = *d as i64;
    }
    n
}

/// Whether something of this shape can be had: four dimensions, or six of which four are more than one
fn holds(shape: &[usize]) -> bool {
    shape.len() <= 6 && (shape.len() <= 4 || shape.iter().filter(|d| **d != 1).count() <= 4) && shape.iter().all(|d| (1..=MOST_SIDE).contains(d))
}

impl Node {
    fn whole(&self, name: &str, otherwise: i64) -> Said<i64> {
        match self.attributes.get(name) {
            None => Ok(otherwise),
            Some(Attribute::Whole(i)) => Ok(*i),
            Some(_) => bad(self, name),
        }
    }
    fn real(&self, name: &str, otherwise: f32) -> Said<f32> {
        match self.attributes.get(name) {
            None => Ok(otherwise),
            Some(Attribute::Real(r)) if r.is_finite() => Ok(*r),
            Some(_) => bad(self, name),
        }
    }
    fn wholes<const N: usize>(&self, name: &str, otherwise: [i64; N]) -> Said<[i64; N]> {
        match self.attributes.get(name) {
            None => Ok(otherwise),
            Some(Attribute::Wholes(v)) => v.as_slice().try_into().or_else(|_| bad(self, name)),
            Some(_) => bad(self, name),
        }
    }
    fn is(&self, name: &str, allowed: &[&str]) -> Said<()> {
        match self.attributes.get(name) {
            None => Ok(()),
            Some(Attribute::Text(t)) if allowed.contains(&t.as_str()) => Ok(()),
            Some(_) => bad(self, name),
        }
    }
}

impl<'a> Plan<'a> {
    fn room(&mut self, shape: &[usize]) -> Said<()> {
        if !holds(shape) {
            return Err("the model makes something of a shape Commonty can't hold".into());
        }
        self.made = count(shape).and_then(|n| self.made.checked_add(n)).filter(|n| *n <= MOST_MADE).ok_or("the model needs too much memory")?;
        Ok(())
    }

    fn weight(&mut self, shape: &[usize], numbers: impl Into<Cow<'a, [f32]>>) -> Said<Made> {
        let numbers = numbers.into();
        if !holds(shape) || count(shape) != Some(numbers.len()) {
            return Err("the model's numbers don't fit their shape".into());
        }
        self.turned(shape, || numbers)
    }

    /// The same, of numbers that are laid out anew for the engine, which is done once
    fn turned(&mut self, shape: &[usize], numbers: impl FnOnce() -> Cow<'a, [f32]>) -> Said<Made> {
        let numbers = if self.again { Cow::default() } else { numbers() };
        // one would only make faces that are like nothing, or everything
        if numbers.iter().any(|n| !n.is_finite()) {
            return Err("the model has numbers in it that are none".into());
        }
        self.things.push(Thing::Weight { ne: ne(shape), numbers, by: Vec::new() });
        Ok(Made { at: self.things.len() - 1, shape: shape.to_vec() })
    }

    fn step(&mut self, op: Op, from: &[&Made], p: [i64; 8], shape: Vec<usize>) -> Said<Made> {
        self.room(&shape)?;
        self.things.push(Thing::Step { op, from: from.iter().map(|m| m.at).collect(), p });
        Ok(Made { at: self.things.len() - 1, shape })
    }

    fn effort(&mut self, n: &[usize]) -> Said<()> {
        let w = n.iter().try_fold(1u64, |a, b| a.checked_mul(*b as u64)).and_then(|w| self.work.checked_add(w));
        self.work = w.filter(|w| *w <= MOST_WORK).ok_or("the model is too large to run on a computer")?;
        Ok(())
    }

    fn shaped(&mut self, x: &Made, shape: Vec<usize>) -> Said<Made> {
        if count(&shape) != count(&x.shape) {
            return Err("the model makes a shape of another size".into());
        }
        let n = ne(&shape);
        self.step(Op::Shape, &[x], [n[0], n[1], n[2], n[3], 0, 0, 0, 0], shape)
    }
}

const P: [i64; 8] = [0; 8];

struct Reading<'a> {
    plan: Plan<'a>,
    have: HashMap<&'a str, Value<'a>>,
    /// how often each thing is asked for
    uses: HashMap<&'a str, usize>,
    /// a step's own weights, to put a later scaling into
    kernels: HashMap<usize, (usize, Option<usize>)>,
    gelus: Gelus<'a>,
}

impl<'a> Reading<'a> {
    fn get(&self, node: &Node, i: usize) -> Said<Value<'a>> {
        match node.from.get(i) {
            Some(n) if !n.is_empty() => self.have.get(n.as_str()).cloned().ok_or_else(|| "the model takes something it never made".into()),
            _ => bad(node, "something is missing"),
        }
    }
    fn has(&self, node: &Node, i: usize) -> bool {
        node.from.get(i).is_some_and(|n| !n.is_empty())
    }
    fn made(&mut self, node: &Node, i: usize) -> Said<Made> {
        match self.get(node, i)? {
            Value::Made(m) => Ok(m),
            Value::Given(Tensor { shape, numbers: Numbers::Real(n) }) => self.plan.weight(shape, n),
            _ => bad(node, "whole numbers where a picture belongs"),
        }
    }
    fn given(&self, node: &Node, i: usize) -> Said<(&'a [usize], &'a [f32])> {
        match self.get(node, i)? {
            Value::Given(Tensor { shape, numbers: Numbers::Real(n) }) => Ok((shape, n)),
            _ => bad(node, "its numbers are not in the file"),
        }
    }
    fn whole(&self, node: &Node, i: usize) -> Said<Vec<i64>> {
        match self.get(node, i)? {
            Value::Whole(w) => Ok(w),
            Value::Given(Tensor { numbers: Numbers::Whole(w), .. }) => Ok(w.clone()),
            _ => bad(node, "a shape that depends on the picture"),
        }
    }

    fn picture(&mut self, node: &Node, i: usize) -> Said<(Made, [usize; 4])> {
        let x = self.made(node, i)?;
        let s = x.shape.as_slice().try_into().or_else(|_| bad(node, "not a picture"))?;
        Ok((x, s))
    }

    /// One number a channel: as many as the channels, or one for all
    fn channels(&self, node: &Node, i: usize, channels: usize) -> Said<Vec<f32>> {
        let (_, n) = self.given(node, i)?;
        match n.len() {
            1 => Ok(vec![n[0]; channels]),
            k if k == channels => Ok(n.to_vec()),
            _ => bad(node, "not one number a channel"),
        }
    }

    /// x times `by`, and `more` added, a number for each channel: put into the
    /// kernel of the step that made x where that is asked for by nobody else
    fn scaled(&mut self, name: &str, x: Made, by: Vec<f32>, more: Vec<f32>) -> Said<Made> {
        if let Some(&(kernel, added)) = self.kernels.get(&x.at).filter(|_| self.uses.get(name) == Some(&1)) {
            if let (Some(a), Some(Thing::Weight { .. })) = (added, self.plan.things.get(kernel)) {
                if self.plan.again {
                    return Ok(x);
                }
                if let Thing::Weight { by: before, .. } = &mut self.plan.things[kernel] {
                    if before.is_empty() {
                        before.resize(by.len(), 1.0);
                    }
                    before.iter_mut().zip(&by).for_each(|(b, s)| *b *= s);
                }
                if let Thing::Weight { numbers, .. } = &mut self.plan.things[a] {
                    for ((v, s), m) in numbers.to_mut().iter_mut().zip(&by).zip(&more) {
                        *v = *v * s + m;
                    }
                }
                return Ok(x);
            }
        }
        // ggml's channels are its third dimension: whatever has fewer than four is laid out as a picture for it
        let wide = match *x.shape.as_slice() {
            [n, c] => self.plan.shaped(&x, vec![n, c, 1, 1])?,
            [n, c, w] => self.plan.shaped(&x, vec![n, c, 1, w])?,
            [_, _, _, _] => x.clone(),
            _ => return Err("the model scales something of a shape Commonty can't hold".into()),
        };
        // one number for all stays one: how many places there are may be the picture's own size
        let one = |v: &[f32]| v.windows(2).all(|p| p[0].to_bits() == p[1].to_bits());
        let n = if one(&by) && one(&more) { 1 } else { by.len() };
        let (by, more) = (by[..n].to_vec(), more[..n].to_vec());
        let (by, more) = (self.plan.weight(&[n], by)?, self.plan.weight(&[n], more)?);
        let y = self.plan.step(Op::Scale, &[&wide, &by, &more], P, wide.shape.clone())?;
        if x.shape.len() == 4 { Ok(y) } else { self.plan.shaped(&y, x.shape) }
    }

    fn conv(&mut self, node: &Node) -> Said<Made> {
        let (mut x, mut s) = self.picture(node, 0)?;
        let (k, numbers) = self.given(node, 1)?;
        let &[out, each, kh, kw] = k else { return bad(node, "not a flat kernel") };
        let [down, across] = node.wholes("strides", [1, 1])?;
        let [dd, da] = node.wholes("dilations", [1, 1])?;
        let pads = edges(node, &s, [kh, kw], [down, across], [dd, da])?;
        let group = node.whole("group", 1)?;
        let small = |v: i64, least: i64| (least..=64).contains(&v);
        if !small(down, 1) || !small(across, 1) || !small(dd, 1) || !small(da, 1) || !pads.iter().all(|p| small(*p, 0)) || kh.max(kw) > 64 || out == 0 || s[0] != 1 {
            return bad(node, "its sizes");
        }
        let alone = group > 1;
        if (alone && (group as usize != s[1] || out != s[1] || each != 1)) || (!alone && (group != 1 || each != s[1])) {
            return bad(node, "its groups");
        }
        let [top, left, bottom, right] = pads;
        let mut pad = (left, top);
        if (top, left) != (bottom, right) {
            s = [s[0], s[1], s[2] + (top + bottom) as usize, s[3] + (left + right) as usize];
            x = self.plan.step(Op::Pad, &[&x], [left, right, top, bottom, 0, 0, 0, 0], s.to_vec())?;
            pad = (0, 0);
        }
        let side = |size: usize, pad: i64, k: usize, stride: i64, apart: i64| {
            let (size, reach) = (size as i64 + 2 * pad, apart * (k as i64 - 1) + 1);
            (size >= reach).then(|| ((size - reach) / stride + 1) as usize)
        };
        let (Some(h), Some(w)) = (side(s[2], pad.1, kh, down, dd), side(s[3], pad.0, kw, across, da)) else { return bad(node, "a picture smaller than its kernel") };
        self.plan.effort(&[h, w, out, each, kh, kw])?;
        let added = if self.has(node, 2) { self.channels(node, 2, out)? } else { vec![0.0; out] };
        let (kernel, added) = (self.plan.weight(k, numbers)?, self.plan.weight(&[1, out, 1, 1], added)?);
        let p = [across, down, pad.0, pad.1, da, dd, w as i64, h as i64];
        let y = self.plan.step(if alone { Op::Each } else { Op::Conv }, &[&x, &kernel, &added], p, vec![1, out, h, w])?;
        self.kernels.insert(y.at, (kernel.at, Some(added.at)));
        Ok(y)
    }

    /// A kernel as large as its stride, each place of the smaller picture making a square of its own: what such a square
    /// holds are channels first, and laid out after
    fn grow(&mut self, node: &Node) -> Said<Made> {
        node.is("auto_pad", &["NOTSET", "VALID"])?;
        let (x, s) = self.picture(node, 0)?;
        let (k, numbers) = self.given(node, 1)?;
        let &[each, out, side, across] = k else { return bad(node, "not a flat kernel") };
        let b = side as i64;
        if node.whole("group", 1)? != 1 || each != s[1] || out == 0 || side != across || !(1..=8).contains(&side) || node.wholes("strides", [1, 1])? != [b, b]
            || node.wholes("pads", [0; 4])? != [0; 4] || node.wholes("dilations", [1, 1])? != [1, 1] || node.wholes("output_padding", [0, 0])? != [0, 0] {
            return bad(node, "its sizes");
        }
        let added = if self.has(node, 2) { self.channels(node, 2, out)? } else { vec![0.0; out] };
        let many = side * side * out;
        let turned = || (0..many).flat_map(|m| (0..each).map(move |e| numbers[(e * out + m % out) * side * side + m / out])).collect();
        self.plan.effort(&[s[2], s[3], many, each])?;
        let (kernel, added) = (self.plan.turned(&[many, each, 1, 1], turned)?, self.plan.weight(&[1, many, 1, 1], added.repeat(side * side))?);
        let y = self.plan.step(Op::Conv, &[&x, &kernel, &added], [1, 1, 0, 0, 1, 1, s[3] as i64, s[2] as i64], vec![s[0], many, s[2], s[3]])?;
        self.plan.step(Op::Depth, &[&y], [b, 0, 0, 0, 0, 0, 0, 0], vec![s[0], out, s[2] * side, s[3] * side])
    }

    fn depth(&mut self, node: &Node) -> Said<Made> {
        let (x, s) = self.picture(node, 0)?;
        node.is("mode", &["DCR", "CRD"])?;
        let by = node.whole("blocksize", 0)?;
        if !(1..=8).contains(&by) || s[0] != 1 || !s[1].is_multiple_of((by * by) as usize) {
            return bad(node, "its sizes");
        }
        let (b, last) = (by as usize, matches!(node.attributes.get("mode"), Some(Attribute::Text(t)) if t == "CRD"));
        self.plan.step(Op::Depth, &[&x], [by, i64::from(last), 0, 0, 0, 0, 0, 0], vec![s[0], s[1] / (b * b), s[2] * b, s[3] * b])
    }

    /// Summed over some dimensions, or the middle of them, each of which stays as one
    fn sum(&mut self, node: &Node, mean: bool) -> Said<Made> {
        let mut y = self.made(node, 0)?;
        let r = y.shape.len();
        let axes = match node.attributes.get("axes") {
            Some(Attribute::Wholes(a)) => a.clone(),
            None if self.has(node, 1) => self.whole(node, 1)?,
            _ => return bad(node, "which dimensions"),
        };
        let mut axes = axes.iter().map(|a| axis(node, *a, r)).collect::<Said<Vec<_>>>()?;
        axes.sort_unstable();
        axes.dedup();
        if r > 4 || node.whole("keepdims", 1)? != 1 {
            return bad(node, "its dimensions");
        }
        for a in axes {
            // ggml sums its fastest dimension: the two change places, and back
            let mut p = [0, 1, 2, 3, 0, 0, 0, 0];
            p.swap(0, r - 1 - a);
            let mut shape = y.shape.clone();
            shape.swap(a, r - 1);
            if a != r - 1 {
                y = self.plan.step(Op::Turn, &[&y], p, shape.clone())?;
            }
            shape[r - 1] = 1;
            let of = if mean { y.shape[r - 1] as i64 } else { 1 };
            y = self.plan.step(Op::Sum, &[&y], [of, 0, 0, 0, 0, 0, 0, 0], shape.clone())?;
            if a != r - 1 {
                shape.swap(a, r - 1);
                y = self.plan.step(Op::Turn, &[&y], p, shape)?;
            }
        }
        Ok(y)
    }

    fn between(&mut self, x: &Made, least: f32, most: f32) -> Said<Made> {
        self.plan.step(Op::Clip, &[x], [i64::from(least.to_bits()), i64::from(most.to_bits()), 0, 0, 0, 0, 0, 0], x.shape.clone())
    }

    fn clip(&mut self, node: &Node) -> Said<Made> {
        let x = self.made(node, 0)?;
        let end = |i: usize, name: &str, otherwise: f32| {
            if self.has(node, i) { let (_, n) = self.given(node, i)?; if let [v] = n { Ok(*v) } else { bad(node, name) } } else { node.real(name, otherwise) }
        };
        let (least, most) = (end(1, "min", f32::MIN)?, end(2, "max", f32::MAX)?);
        if least.is_nan() || most.is_nan() || least > most {
            return bad(node, "its ends");
        }
        self.between(&x, least, most)
    }

    /// Two things together: with the same shape, or one of them repeated
    fn both(&mut self, node: &Node, op: Op) -> Said<Made> {
        let (a, b) = (self.get(node, 0)?, self.get(node, 1)?);
        // one number a channel, or one for all, from the file
        let channel = |t: &Tensor, x: &Made| {
            let Numbers::Real(n) = &t.numbers else { return None };
            let c = *x.shape.get(1)?;
            // lined up from the last dimension, as ONNX does
            let on_channels = n.len() == 1 || (n.len() == c && t.shape.len() + 1 >= x.shape.len() && t.shape[t.shape.len() + 1 - x.shape.len()] == c);
            on_channels.then(|| if n.len() == 1 { vec![n[0]; c] } else { n.clone() })
        };
        let turns = matches!(op, Op::Less | Op::Over);
        if let (Value::Made(x), Value::Given(t), _) | (Value::Given(t), Value::Made(x), false) = (a, b, turns) {
            if let Some(n) = channel(t, &x).filter(|_| x.shape.len() <= 4) {
                let (nought, one) = (vec![0.0; n.len()], vec![1.0; n.len()]);
                let by = match op {
                    Op::Mul => (n, nought),
                    Op::Over => (n.iter().map(|v| 1.0 / v).collect(), nought),
                    Op::Less => (one, n.iter().map(|v| -v).collect()),
                    _ => (one, n),
                };
                let name = if matches!(self.get(node, 0)?, Value::Made(_)) { &node.from[0] } else { &node.from[1] };
                return self.scaled(name, x, by.0, by.1);
            }
        }
        let (a, b) = (self.made(node, 0)?, self.made(node, 1)?);
        // the larger first: ggml repeats the second
        let (a, b) = if turns || count(&a.shape) >= count(&b.shape) { (a, b) } else { (b, a) };
        if a.shape.len().max(b.shape.len()) > 4 || ne(&a.shape).iter().zip(ne(&b.shape)).any(|(a, b)| a % b != 0 || (b != 1 && b != *a)) {
            return bad(node, "shapes that don't go together");
        }
        let shape = a.shape.clone();
        self.plan.step(op, &[&a, &b], P, shape)
    }

    fn resize(&mut self, node: &Node) -> Said<Made> {
        node.is("mode", &["nearest", "linear"])?;
        let smooth = matches!(node.attributes.get("mode"), Some(Attribute::Text(t)) if t == "linear");
        if smooth {
            // (an Upsample counts its pixels in another way)
            node.is("coordinate_transformation_mode", if node.op == "Upsample" { &[] } else { &["half_pixel"] })?;
            if node.op == "Upsample" || node.whole("antialias", 0)? != 0 {
                return bad(node, "mode");
            }
        } else {
            node.is("coordinate_transformation_mode", &["asymmetric", "half_pixel"])?;
            node.is("nearest_mode", &["floor", "round_prefer_floor"])?;
        }
        let (x, s) = self.picture(node, 0)?;
        // Upsample has its scales second, Resize third, and then sizes
        let scales = if node.op == "Upsample" { 1 } else { 2 };
        let to: Vec<usize> = match self.get(node, scales) {
            Ok(Value::Given(Tensor { numbers: Numbers::Real(by), .. })) if by.len() == 4 => s.iter().zip(by).map(|(d, b)| (*d as f32 * b.clamp(0.0, 64.0)) as usize).collect(),
            _ => self.whole(node, 3)?.iter().map(|d| usize::try_from(*d).unwrap_or(0)).collect(),
        };
        // by whole numbers alone: then every way of counting pixels is the same one
        if to.len() != 4 || to[..2] != s[..2] || (2..4).any(|i| to[i] == 0 || !to[i].is_multiple_of(s[i]) || to[i] / s[i] > 64) {
            return bad(node, "its size");
        }
        self.plan.step(if smooth { Op::Smooth } else { Op::Nearest }, &[&x], [to[3] as i64, to[2] as i64, 0, 0, 0, 0, 0, 0], to)
    }

    fn reshape(&mut self, node: &Node) -> Said<Made> {
        let x = self.made(node, 0)?;
        let to = self.whole(node, 1)?;
        if to.len() > 6 || node.whole("allowzero", 0)? != 0 {
            return bad(node, "its shape");
        }
        let all = count(&x.shape).unwrap_or(0);
        let mut shape = Vec::new();
        for (i, d) in to.iter().enumerate() {
            shape.push(match *d {
                0 => *x.shape.get(i).ok_or("the model makes a shape of another size")?,
                -1 => 0,
                d => usize::try_from(d).or_else(|_| bad(node, "its shape"))?,
            });
        }
        let known = count(&shape.iter().map(|d| (*d).max(1)).collect::<Vec<_>>()).unwrap_or(0);
        match shape.iter().filter(|d| **d == 0).count() {
            0 => {}
            1 if known > 0 && all.is_multiple_of(known) => shape.iter_mut().filter(|d| **d == 0).for_each(|d| *d = all / known),
            _ => return bad(node, "its shape"),
        }
        self.plan.shaped(&x, shape)
    }

    fn turn(&mut self, node: &Node) -> Said<Made> {
        let x = self.made(node, 0)?;
        let r = x.shape.len();
        let perm: Vec<usize> = match node.attributes.get("perm") {
            Some(Attribute::Wholes(p)) => p.iter().map(|d| usize::try_from(*d).unwrap_or(r)).collect(),
            None => (0..r).rev().collect(),
            _ => return bad(node, "perm"),
        };
        let mut sorted = perm.clone();
        sorted.sort_unstable();
        if sorted != (0..r).collect::<Vec<_>>() {
            return bad(node, "perm");
        }
        let whole = perm.iter().map(|d| x.shape[*d]).collect();
        if r > 4 {
            // those of one go nowhere
            let kept: Vec<usize> = (0..r).filter(|d| x.shape[*d] != 1).collect();
            let low = self.plan.shaped(&x, kept.iter().map(|d| x.shape[*d]).collect())?;
            let perm: Vec<usize> = perm.iter().filter_map(|d| kept.iter().position(|k| k == d)).collect();
            let y = self.turned(&low, &perm)?;
            return self.plan.shaped(&y, whole);
        }
        self.turned(&x, &perm)
    }

    fn turned(&mut self, x: &Made, perm: &[usize]) -> Said<Made> {
        let r = perm.len();
        // ggml asks where each of its dimensions goes, counted from the fastest
        let mut p = [0, 1, 2, 3, 0, 0, 0, 0];
        for (to, from) in perm.iter().enumerate() {
            p[r - 1 - from] = (r - 1 - to) as i64;
        }
        let shape = perm.iter().map(|d| x.shape[*d]).collect();
        self.plan.step(Op::Turn, &[x], p, shape)
    }

    /// One part of it along one dimension
    fn part(&mut self, node: &Node, x: &Made) -> Said<Made> {
        let (from, to) = (self.whole(node, 1)?, self.whole(node, 2)?);
        let (&[from], &[to]) = (from.as_slice(), to.as_slice()) else { return bad(node, "its ends") };
        if self.has(node, 4) && self.whole(node, 4)? != [1] {
            return bad(node, "its steps");
        }
        let a = match if self.has(node, 3) { self.whole(node, 3)? } else { vec![0] }.as_slice() {
            [a] => axis(node, *a, x.shape.len())?,
            _ => return bad(node, "axis"),
        };
        let (from, to) = (end(from, x.shape[a]), end(to, x.shape[a]));
        if from >= to {
            return bad(node, "its ends");
        }
        // three dimensions are enough: what is before it, it, and what is after
        let low = self.plan.shaped(x, vec![x.shape[..a].iter().product(), x.shape[a], x.shape[a + 1..].iter().product()])?;
        let y = self.plan.step(Op::Part, &[&low], [1, from as i64, (to - from) as i64, 0, 0, 0, 0, 0], vec![low.shape[0], to - from, low.shape[2]])?;
        let mut shape = x.shape.clone();
        shape[a] = to - from;
        self.plan.shaped(&y, shape)
    }

    /// Dimensions of one put in, or taken out
    fn ones(&mut self, node: &Node, x: &Made) -> Said<Made> {
        let axes = match node.attributes.get("axes") {
            Some(Attribute::Wholes(a)) => Some(a.clone()),
            None if self.has(node, 1) => Some(self.whole(node, 1)?),
            _ => None,
        };
        let r = x.shape.len();
        let shape = if node.op == "Squeeze" {
            let gone = match axes {
                Some(a) => a.iter().map(|a| axis(node, *a, r)).collect::<Said<Vec<_>>>()?,
                None => (0..r).filter(|d| x.shape[*d] == 1).collect(),
            };
            (0..r).filter(|d| !gone.contains(d)).map(|d| x.shape[d]).collect()
        } else {
            let axes = axes.unwrap_or_default();
            let all = r + axes.len();
            let put = axes.iter().map(|a| axis(node, *a, all)).collect::<Said<HashSet<_>>>()?;
            if put.len() != axes.len() {
                return bad(node, "axis");
            }
            let mut old = x.shape.iter();
            (0..all).filter_map(|d| if put.contains(&d) { Some(1) } else { old.next().copied() }).collect()
        };
        self.plan.shaped(x, shape)
    }

    fn concat(&mut self, node: &Node) -> Said<Value<'a>> {
        let axis = node.whole("axis", 0)?;
        if let Ok(parts) = (0..node.from.len()).map(|i| self.whole(node, i)).collect::<Said<Vec<_>>>() {
            let all = parts.concat();
            return if axis == 0 && all.len() <= 64 { Ok(Value::Whole(all)) } else { bad(node, "axis") };
        }
        let mut x = self.made(node, 0)?;
        let r = x.shape.len() as i64;
        let axis = if axis < 0 { axis + r } else { axis };
        if !(0..r).contains(&axis) || r > 4 {
            return bad(node, "axis");
        }
        for i in 1..node.from.len() {
            let y = self.made(node, i)?;
            let mut shape = x.shape.clone();
            if y.shape.len() != shape.len() || y.shape.iter().zip(&shape).enumerate().any(|(i, (a, b))| a != b && i != axis as usize) {
                return bad(node, "shapes that don't go together");
            }
            shape[axis as usize] += y.shape[axis as usize];
            x = self.plan.step(Op::Concat, &[&x, &y], [r - 1 - axis, 0, 0, 0, 0, 0, 0, 0], shape)?;
        }
        Ok(Value::Made(x))
    }

    fn full(&mut self, node: &Node) -> Said<Made> {
        let x = self.made(node, 0)?;
        let gemm = node.op == "Gemm";
        let Some((&wide, before)) = x.shape.split_last().filter(|_| x.shape.len() <= 4) else { return bad(node, "its shapes") };
        // the rows of one thing with the columns of another
        if let (Value::Made(y), false) = (self.get(node, 1)?, gemm) {
            let r = x.shape.len();
            if r < 2 || y.shape.len() != r || y.shape[..r - 2] != x.shape[..r - 2] || y.shape[r - 2] != wide {
                return bad(node, "its shapes");
            }
            let mut perm: Vec<usize> = (0..r).collect();
            perm.swap(r - 1, r - 2);
            let out = y.shape[r - 1];
            let y = self.turned(&y, &perm)?;
            self.plan.effort(&[count(&x.shape).unwrap_or(usize::MAX), out])?;
            return self.plan.step(Op::Full, &[&x, &y], P, [before, &[out]].concat());
        }
        let (shape, numbers) = self.given(node, 1)?;
        let &[a, b] = shape else { return bad(node, "its shapes") };
        let turned = gemm && node.whole("transB", 0)? == 1;
        if gemm && (x.shape.len() != 2 || node.whole("transA", 0)? != 0 || node.real("alpha", 1.0)? != 1.0 || node.real("beta", 1.0)? != 1.0) {
            return bad(node, "its numbers");
        }
        let (out, into) = if turned { (a, b) } else { (b, a) };
        if into != wide || out == 0 {
            return bad(node, "its shapes");
        }
        let rows = || if turned { numbers.into() } else { (0..out).flat_map(|o| (0..into).map(move |i| numbers[i * out + o])).collect() };
        self.plan.effort(&[count(before).unwrap_or(usize::MAX), out, into])?;
        let matrix = self.plan.turned(&[out, into], rows)?;
        let added = if gemm && self.has(node, 2) { self.channels(node, 2, out)? } else { vec![0.0; out] };
        let added = self.plan.weight(&[1, out], added)?;
        self.plan.step(Op::Full, &[&x, &matrix, &added], P, [before, &[out]].concat())
    }

    fn node(&mut self, node: &'a Node) -> Said<Value<'a>> {
        let made = match node.op.as_str() {
            "Constant" => {
                return match node.attributes.get("value").or(node.attributes.get("value_ints")) {
                    Some(Attribute::Tensor(t)) => Ok(Value::Given(t)),
                    Some(Attribute::Wholes(w)) => Ok(Value::Whole(w.clone())),
                    _ => bad(node, "value"),
                };
            }
            "Identity" | "Dropout" => {
                let same = self.get(node, 0)?;
                // it has two names now: counting one of them says nothing of the other
                if let Value::Made(m) = &same {
                    self.kernels.remove(&m.at);
                }
                return Ok(same);
            }
            "Conv" => self.conv(node)?,
            "BatchNormalization" => {
                let x = self.made(node, 0)?;
                let c = *x.shape.get(1).ok_or("not a picture")?;
                if node.whole("training_mode", 0)? != 0 {
                    return bad(node, "training");
                }
                let eps = node.real("epsilon", 1e-5)?;
                let [scale, more, mean, varied] = [1, 2, 3, 4].map(|i| self.channels(node, i, c));
                let (scale, more, mean, varied) = (scale?, more?, mean?, varied?);
                let by: Vec<f32> = scale.iter().zip(&varied).map(|(s, v)| s / (v + eps).sqrt()).collect();
                let more: Vec<f32> = more.iter().zip(&mean).zip(&by).map(|((b, m), s)| b - m * s).collect();
                if by.iter().chain(&more).any(|v| !v.is_finite()) {
                    return bad(node, "its numbers");
                }
                self.scaled(&node.from[0], x, by, more)?
            }
            "InstanceNormalization" => {
                let x = self.made(node, 0)?;
                let &[1, c, ref rest @ ..] = x.shape.as_slice() else { return bad(node, "not a picture") };
                let (by, more) = (self.channels(node, 1, c)?, self.channels(node, 2, c)?);
                let eps = node.real("epsilon", 1e-5)?;
                let flat = self.plan.shaped(&x, vec![1, 1, c, rest.iter().product()])?;
                let y = self.plan.step(Op::Norm, &[&flat], [i64::from(eps.to_bits()), 0, 0, 0, 0, 0, 0, 0], flat.shape.clone())?;
                let y = self.plan.shaped(&y, x.shape.clone())?;
                if by.iter().all(|v| *v == 1.0) && more.iter().all(|v| *v == 0.0) { y } else { self.scaled("", y, by, more)? }
            }
            "PRelu" => {
                let x = self.made(node, 0)?;
                let c = *x.shape.get(1).ok_or("not a picture")?;
                if x.shape.len() != 4 {
                    return bad(node, "not a picture");
                }
                let slope = self.channels(node, 1, c)?;
                let slope = self.plan.weight(&[c], slope)?;
                self.plan.step(Op::Prelu, &[&x, &slope], P, x.shape.clone())?
            }
            "Relu" | "Sigmoid" => {
                let x = self.made(node, 0)?;
                self.plan.step(if node.op == "Relu" { Op::Relu } else { Op::Sigmoid }, &[&x], P, x.shape.clone())?
            }
            "Softmax" => {
                let x = self.made(node, 0)?;
                let axis = node.whole("axis", -1)?;
                if axis != -1 && axis != x.shape.len() as i64 - 1 {
                    return bad(node, "axis");
                }
                self.plan.step(Op::Softmax, &[&x], P, x.shape.clone())?
            }
            "Add" => self.both(node, Op::Add)?,
            "Mul" => self.both(node, Op::Mul)?,
            "Sub" => self.both(node, Op::Less)?,
            "Div" => self.both(node, Op::Over)?,
            "Pow" => {
                let x = self.made(node, 0)?;
                if self.given(node, 1)?.1 != [2.0] {
                    return bad(node, "not a square");
                }
                self.plan.step(Op::Square, &[&x], P, x.shape.clone())?
            }
            "Sqrt" => {
                let x = self.made(node, 0)?;
                self.plan.step(Op::Root, &[&x], P, x.shape.clone())?
            }
            "HardSigmoid" => {
                let x = self.made(node, 0)?;
                let (by, more) = (node.real("alpha", 0.2)?, node.real("beta", 0.5)?);
                let c = *x.shape.get(1).filter(|_| x.shape.len() <= 4).ok_or("not a picture")?;
                let y = self.scaled(&node.from[0], x, vec![by; c], vec![more; c])?;
                self.between(&y, 0.0, 1.0)?
            }
            "MaxPool" | "AveragePool" => {
                let (x, s) = self.picture(node, 0)?;
                let [kh, kw] = node.wholes("kernel_shape", [0, 0])?;
                let [down, across] = node.wholes("strides", [1, 1])?;
                if node.wholes("dilations", [1, 1])? != [1, 1] || node.whole("ceil_mode", 0)? != 0 || ![kh, kw, down, across].iter().all(|v| (1..=64).contains(v)) {
                    return bad(node, "its sizes");
                }
                let [top, left, bottom, right] = edges(node, &s, [kh as usize, kw as usize], [down, across], [1, 1])?;
                let (high, wide) = (s[2] as i64 + top + bottom - kh, s[3] as i64 + left + right - kw);
                // no place may see nothing of the picture
                if high < 0 || wide < 0 || [top, bottom].iter().any(|e| *e >= kh) || [left, right].iter().any(|e| *e >= kw) || (node.op != "MaxPool" && node.whole("count_include_pad", 0)? != 0 && [top, left, bottom, right] != [0; 4]) {
                    return bad(node, "its edges");
                }
                let shape = vec![s[0], s[1], (high / down) as usize + 1, (wide / across) as usize + 1];
                self.plan.effort(&[count(&shape).unwrap_or(usize::MAX), kh as usize, kw as usize])?;
                self.plan.step(if node.op == "MaxPool" { Op::Pool } else { Op::Middle }, &[&x], [across, down, left, top, kw, kh, shape[3] as i64, shape[2] as i64], shape)?
            }
            "GlobalAveragePool" => {
                let (x, s) = self.picture(node, 0)?;
                self.plan.step(Op::Middle, &[&x], [1, 1, 0, 0, s[3] as i64, s[2] as i64, 1, 1], vec![s[0], s[1], 1, 1])?
            }
            "ConvTranspose" => self.grow(node)?,
            "DepthToSpace" => self.depth(node)?,
            "ReduceSum" => self.sum(node, false)?,
            "ReduceMean" => self.sum(node, true)?,
            "Clip" => self.clip(node)?,
            "Resize" | "Upsample" => self.resize(node)?,
            "Pad" => {
                let (x, s) = self.picture(node, 0)?;
                node.is("mode", &["constant"])?;
                if self.has(node, 2) && self.given(node, 2)?.1 != [0.0] {
                    return bad(node, "not with nought");
                }
                let pads = self.whole(node, 1)?;
                let &[0, c0, h0, w0, 0, c1, h1, w1] = pads.as_slice() else { return bad(node, "its sizes") };
                if ![c0, h0, w0, c1, h1, w1].iter().all(|v| (0..=4096).contains(v)) {
                    return bad(node, "its sizes");
                }
                let shape = vec![s[0], s[1] + (c0 + c1) as usize, s[2] + (h0 + h1) as usize, s[3] + (w0 + w1) as usize];
                self.plan.step(Op::Pad, &[&x], [w0, w1, h0, h1, c0, c1, 0, 0], shape)?
            }
            "Flatten" => {
                let x = self.made(node, 0)?;
                if node.whole("axis", 1)? != 1 || x.shape.len() < 2 {
                    return bad(node, "axis");
                }
                let shape = vec![x.shape[0], x.shape[1..].iter().product()];
                self.plan.shaped(&x, shape)?
            }
            "Reshape" => self.reshape(node)?,
            "Transpose" => self.turn(node)?,
            "Concat" => return self.concat(node),
            "Gemm" | "MatMul" => self.full(node)?,
            // the sums with shapes that a network of any size writes down
            "Shape" => {
                let shape = match self.get(node, 0)? {
                    Value::Made(m) => m.shape,
                    Value::Given(t) => t.shape.clone(),
                    Value::Whole(w) => vec![w.len()],
                };
                return Ok(Value::Whole(shape.iter().map(|d| *d as i64).collect()));
            }
            "Gather" => {
                let (all, which) = (self.whole(node, 0)?, self.whole(node, 1)?);
                let one = |i: &i64| usize::try_from(if *i < 0 { i + all.len() as i64 } else { *i }).ok().and_then(|i| all.get(i).copied());
                return match which.iter().map(one).collect::<Option<Vec<_>>>() {
                    Some(v) if node.whole("axis", 0)? == 0 => Ok(Value::Whole(v)),
                    _ => bad(node, "out of its bounds"),
                };
            }
            "Unsqueeze" | "Squeeze" | "Cast" => match self.get(node, 0)? {
                Value::Made(x) if node.op != "Cast" => self.ones(node, &x)?,
                // to numbers such as they are already
                Value::Made(x) if node.attributes.get("to") == Some(&Attribute::Whole(1)) => {
                    self.kernels.remove(&x.at);
                    x
                }
                _ => return Ok(Value::Whole(self.whole(node, 0)?)),
            },
            "Slice" => {
                if let Value::Made(x) = self.get(node, 0)? {
                    return Ok(Value::Made(self.part(node, &x)?));
                }
                let all = self.whole(node, 0)?;
                let (from, to) = (self.whole(node, 1)?, self.whole(node, 2)?);
                let (&[from], &[to]) = (from.as_slice(), to.as_slice()) else { return bad(node, "its ends") };
                if self.has(node, 4) && self.whole(node, 4)? != [1] {
                    return bad(node, "its steps");
                }
                return Ok(Value::Whole(all.get(end(from, all.len())..end(to, all.len())).unwrap_or(&[]).to_vec()));
            }
            _ => return bad(node, "not known"),
        };
        Ok(Value::Made(made))
    }
}

/// A dimension's place, counted from the end where it is below nought
fn axis(node: &Node, a: i64, r: usize) -> Said<usize> {
    usize::try_from(if a < 0 { a.saturating_add(r as i64) } else { a }).ok().filter(|a| *a < r).ok_or(()).or_else(|()| bad(node, "axis"))
}

/// Where a part ends, or begins, in something so long
fn end(v: i64, long: usize) -> usize {
    (if v < 0 { v.saturating_add(long as i64) } else { v }).clamp(0, long as i64) as usize
}

/// How much is put round a picture before a kernel goes over it: top, left, bottom, right
fn edges(node: &Node, s: &[usize; 4], kernel: [usize; 2], stride: [i64; 2], apart: [i64; 2]) -> Said<[i64; 4]> {
    if !matches!(node.attributes.get("auto_pad"), Some(Attribute::Text(t)) if t == "SAME_UPPER") {
        node.is("auto_pad", &["NOTSET", "VALID"])?;
        let pads = node.wholes("pads", [0; 4])?;
        return if pads.iter().all(|p| (0..=64).contains(p)) { Ok(pads) } else { bad(node, "its edges") };
    }
    let mut pads = [0; 4];
    for i in 0..2 {
        if !(1..=64).contains(&stride[i]) || !(1..=64).contains(&apart[i]) || !(1..=64).contains(&kernel[i]) {
            return bad(node, "its sizes");
        }
        let (size, reach) = (s[2 + i] as i64, apart[i] * (kernel[i] as i64 - 1) + 1);
        let all = ((size + stride[i] - 1) / stride[i] - 1) * stride[i] + reach - size;
        pads[i] = all.max(0) / 2;
        pads[i + 2] = all.max(0) - pads[i];
    }
    if pads.iter().all(|p| (0..=64).contains(p)) { Ok(pads) } else { bad(node, "its edges") }
}

/// The makers' five steps that are one of ours, `x * (1 + erf(x / sqrt 2)) / 2`: by the place of the last, what it is of; and
/// those that are left out for it
#[derive(Default)]
struct Gelus<'a> {
    last: HashMap<usize, &'a str>,
    gone: HashSet<usize>,
}

fn gelus(file: &Graph) -> Gelus<'_> {
    let mut users: HashMap<&str, Vec<usize>> = HashMap::new();
    file.nodes.iter().enumerate().for_each(|(i, n)| n.from.iter().for_each(|f| users.entry(f).or_default().push(i)));
    let constants: HashMap<&str, &Tensor> = file.nodes.iter().filter(|n| n.op == "Constant").filter_map(|n| match n.attributes.get("value") {
        Some(Attribute::Tensor(t)) => Some((n.to.first()?.as_str(), t)),
        _ => None,
    }).chain(file.given.iter().map(|(n, t)| (n.as_str(), t))).collect();
    // the one step that takes what step `i` makes, if it is this one
    let next = |i: usize, op: &str| {
        let to = file.nodes[i].to.first()?;
        match users.get(to.as_str())?.as_slice() {
            [one] if !file.outputs.contains(to) && file.nodes[*one].op == op => Some((*one, other(&file.nodes[*one], to)?)),
            _ => None,
        }
    };
    fn other<'n>(n: &'n Node, name: &str) -> Option<&'n str> {
        match n.from.as_slice() {
            [a, b] if a == name => Some(b),
            [a, b] if b == name => Some(a),
            [_] => Some(""),
            _ => None,
        }
    }
    let is = |name: &str, v: f32| matches!(constants.get(name), Some(Tensor { numbers: Numbers::Real(n), .. }) if n.len() == 1 && (n[0] - v).abs() < 1e-4);
    let mut out = Gelus::default();
    for (i, div) in file.nodes.iter().enumerate().filter(|(_, n)| n.op == "Div" && n.from.len() == 2) {
        let run = || {
            let (erf, _) = next(i, "Erf")?;
            let (add, one) = next(erf, "Add")?;
            let (mul, x) = next(add, "Mul")?;
            let (last, half) = next(mul, "Mul")?;
            (is(&div.from[1], std::f32::consts::SQRT_2) && is(one, 1.0) && x == div.from[0] && is(half, 0.5)).then_some((last, [i, erf, add, mul]))
        };
        if let Some((last, before)) = run() {
            out.last.insert(last, &div.from[0]);
            out.gone.extend(before);
        }
    }
    out
}

/// The steps for a picture of this shape, and which are the outputs. `again`: without the weights' numbers
fn plan(file: &Graph, input: [usize; 4], again: bool) -> Said<(Plan<'_>, Vec<Made>)> {
    let [(name, wants)] = file.inputs.as_slice() else { return Err("the model wants more than a picture".into()) };
    if wants.len() != 4 || wants.iter().zip(input).skip(1).any(|(w, d)| w.is_some_and(|w| w != d)) || input[0] != 1 {
        return Err("the model wants a picture of another size".into());
    }
    let mut uses = HashMap::new();
    for n in file.nodes.iter().flat_map(|n| &n.from).chain(&file.outputs) {
        *uses.entry(n.as_str()).or_insert(0) += 1;
    }
    let mut plan = Plan { again, ..Plan::default() };
    plan.room(&input)?;
    plan.things.push(Thing::Input(ne(&input)));
    let mut have: HashMap<&str, Value> = file.given.iter().map(|(n, t)| (n.as_str(), Value::Given(t))).collect();
    have.insert(name, Value::Made(Made { at: 0, shape: input.to_vec() }));
    let mut r = Reading { plan, have, uses, kernels: HashMap::new(), gelus: gelus(file) };
    for (i, node) in file.nodes.iter().enumerate() {
        if r.gelus.gone.contains(&i) {
            continue;
        }
        let made = match r.gelus.last.get(&i) {
            Some(x) => match r.have.get(x).cloned() {
                Some(Value::Made(x)) => Value::Made(r.plan.step(Op::Gelu, &[&x], P, x.shape.clone())?),
                _ => return bad(node, "something is missing"),
            },
            None => r.node(node)?,
        };
        let Some(to) = node.to.first() else { return bad(node, "it makes nothing") };
        // what it makes besides is asked for by nobody, or refused when it is
        r.have.insert(to, made);
    }
    let out = file.outputs.iter().map(|o| match r.have.get(o.as_str()) {
        Some(Value::Made(m)) => Ok(m.clone()),
        _ => Err("the model says nothing about the picture".to_string()),
    });
    let out = out.collect::<Said<Vec<_>>>()?;
    Ok((r.plan, out))
}

/// A network made ready for pictures of one size, which can be another later
pub struct Net {
    raw: *mut Raw,
    file: Graph,
    shape: [usize; 4],
    out: Vec<(String, Vec<usize>)>,
    pub said: BTreeMap<String, String>,
    /// read by the engine while it runs
    stop: Arc<AtomicBool>,
}

// used from one thread at a time (`&mut self`), and may move
unsafe impl Send for Net {}

impl Drop for Net {
    fn drop(&mut self) {
        unsafe { ce_net_close(self.raw) }
    }
}

/// What came out of it: a name, its shape and its numbers
pub type Out = (String, Vec<usize>, Vec<f32>);

impl Net {
    /// `input`: the shape of what it is given, as its file says it (pictures, channels, height, width; or the
    /// channels last, where the maker had them so). `stop`: set by whoever wants the processor back, it ends a `run` that
    /// is under way, and no other begins
    pub fn open(file: Graph, input: [usize; 4], threads: u32, stop: Arc<AtomicBool>) -> Result<Net, String> {
        if !cfg!(commonty_nets) {
            return Err("This device cannot run models.".into());
        }
        crate::processor()?;
        // SAFETY: the net keeps `stop` for as long as the engine may read it
        let raw = unsafe { ce_net_open(threads.clamp(1, 64) as c_int, stop.as_ptr().cast()) };
        if raw.is_null() {
            return Err("the engine did not start".into());
        }
        let mut net = Net { raw, said: file.said.clone(), file, shape: [0; 4], out: Vec::new(), stop };
        net.build(input, false)?;
        Ok(net)
    }

    /// For one that never sees a picture of another size: the file's numbers are let go, as the engine has its own
    pub fn of_one_size(mut self) -> Net {
        self.file = Graph::default();
        self
    }

    /// Made ready for pictures of another size, by the same bounds. After a refusal it takes none until one fits
    pub fn shape(&mut self, input: [usize; 4]) -> Result<(), String> {
        if input == self.shape {
            return Ok(());
        }
        self.build(input, true)
    }

    fn build(&mut self, input: [usize; 4], again: bool) -> Result<(), String> {
        let (plan, out) = plan(&self.file, input, again)?;
        self.shape = [0; 4];
        let raw = self.raw;
        // SAFETY: each pointer is of this call, and every number was checked by `plan`; the weights stay until `ready` has
        // copied them, and have a whole part for each of `by`
        unsafe {
            if ce_net_begin(raw, plan.things.len() as c_int) != 0 {
                return Err("not enough memory for the model".into());
            }
            for thing in &plan.things {
                let at = match thing {
                    Thing::Input(ne) => ce_net_input(raw, ne.as_ptr()),
                    Thing::Weight { ne, numbers, by } => {
                        let of = |v: &[f32]| if v.is_empty() { std::ptr::null() } else { v.as_ptr() };
                        ce_net_weight(raw, of(numbers), ne.as_ptr(), of(by), by.len() as i64)
                    }
                    Thing::Step { op, from, p } => {
                        let from: Vec<c_int> = from.iter().map(|f| *f as c_int).collect();
                        ce_net_step(raw, *op as c_int, from.as_ptr(), from.len() as c_int, p.as_ptr())
                    }
                };
                if at < 0 {
                    return Err("the engine did not take the model".into());
                }
            }
            let last: Vec<c_int> = out.iter().map(|m| m.at as c_int).collect();
            if ce_net_ready(raw, last.as_ptr(), last.len() as c_int) != 0 {
                return Err("not enough memory for the model".into());
            }
            if !out.iter().enumerate().all(|(i, m)| ce_net_size(raw, i as c_int) == count(&m.shape).unwrap_or(0) as i64) {
                return Err("the engine did not take the model".into());
            }
        }
        self.out = self.file.outputs.iter().cloned().zip(out.iter().map(|m| m.shape.clone())).collect();
        self.shape = input;
        Ok(())
    }

    /// None: it was stopped
    pub fn run(&mut self, input: &[f32]) -> Result<Option<Vec<Out>>, String> {
        if input.is_empty() || Some(input.len()) != count(&self.shape) {
            return Err("a picture of another size".into());
        }
        if self.stop.load(Relaxed) {
            return Ok(None);
        }
        // SAFETY: as long as the input was made for, and each output as long as `build` found it
        unsafe {
            match ce_net_run(self.raw, input.as_ptr()) {
                0 => {}
                1 => return Ok(None),
                _ => return Err("the engine failed".into()),
            }
            let read = |(i, (name, shape)): (usize, &(String, Vec<usize>))| {
                let mut v = vec![0.0; shape.iter().product()];
                ce_net_read(self.raw, i as c_int, v.as_mut_ptr());
                (name.clone(), shape.clone(), v)
            };
            Ok(Some(self.out.iter().enumerate().map(read).collect()))
        }
    }
}
