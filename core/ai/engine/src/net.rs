//! A plain network that looks at pictures (docs/design/photos.md, People),
//! computed by ggml on the processor. Whatever file it was read from is
//! data of a hostile kind: every step is held here to what it takes and
//! makes before ggml sees it, what it would need is bounded before any room
//! is made, and a step that is not listed is refused. It is run in the
//! models' own process all the same.
use crate::graph::{count, Attribute, Graph, Node, Numbers, Tensor};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_int;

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

native! {
    fn ce_net_open(threads: c_int, tensors: c_int) -> *mut Raw;
    fn ce_net_close(n: *mut Raw);
    fn ce_net_weight(n: *mut Raw, data: *const f32, ne: *const i64) -> c_int;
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
enum Thing {
    Input([i64; 4]),
    Weight { ne: [i64; 4], numbers: Vec<f32> },
    Step { op: Op, from: Vec<usize>, p: [i64; 8] },
}

/// What is to be built: checked, and not yet anything of ggml's
#[derive(Debug, Default)]
struct Plan {
    things: Vec<Thing>,
    made: usize,
    work: u64,
}

type Said<T> = Result<T, String>;

fn bad<T>(node: &Node, why: &str) -> Said<T> {
    Err(format!("the model has a step Commonty can't do ({}: {why})", node.op.chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect::<String>()))
}

/// ggml's shape: the fastest dimension first, four of them
fn ne(shape: &[usize]) -> [i64; 4] {
    let mut n = [1; 4];
    for (to, d) in n.iter_mut().zip(shape.iter().rev()) {
        *to = *d as i64;
    }
    n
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

impl Plan {
    fn room(&mut self, shape: &[usize]) -> Said<()> {
        if shape.len() > 4 || shape.iter().any(|d| *d == 0 || *d > MOST_SIDE) {
            return Err("the model makes something of a shape Commonty can't hold".into());
        }
        self.made = count(shape).and_then(|n| self.made.checked_add(n)).filter(|n| *n <= MOST_MADE).ok_or("the model needs too much memory")?;
        Ok(())
    }

    fn weight(&mut self, shape: &[usize], numbers: Vec<f32>) -> Said<Made> {
        if shape.len() > 4 || shape.iter().any(|d| *d == 0 || *d > MOST_SIDE) || count(shape) != Some(numbers.len()) {
            return Err("the model's numbers don't fit their shape".into());
        }
        // one would only make faces that are like nothing, or everything
        if numbers.iter().any(|n| !n.is_finite()) {
            return Err("the model has numbers in it that are none".into());
        }
        self.things.push(Thing::Weight { ne: ne(shape), numbers });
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
    plan: Plan,
    have: HashMap<&'a str, Value<'a>>,
    /// how often each thing is asked for
    uses: HashMap<&'a str, usize>,
    /// a step's own weights, to put a later scaling into
    kernels: HashMap<usize, (usize, Option<usize>)>,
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
            Value::Given(Tensor { shape, numbers: Numbers::Real(n) }) => self.plan.weight(shape, n.clone()),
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
                if let Thing::Weight { numbers, .. } = &mut self.plan.things[kernel] {
                    let each = numbers.len() / by.len();
                    numbers.chunks_mut(each).zip(&by).for_each(|(k, s)| k.iter_mut().for_each(|v| *v *= s));
                }
                if let Thing::Weight { numbers, .. } = &mut self.plan.things[a] {
                    for ((v, s), m) in numbers.iter_mut().zip(&by).zip(&more) {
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
            _ => x.clone(),
        };
        let n = by.len();
        let (by, more) = (self.plan.weight(&[n], by)?, self.plan.weight(&[n], more)?);
        let y = self.plan.step(Op::Scale, &[&wide, &by, &more], P, wide.shape.clone())?;
        if x.shape.len() == 4 { Ok(y) } else { self.plan.shaped(&y, x.shape) }
    }

    fn conv(&mut self, node: &Node) -> Said<Made> {
        node.is("auto_pad", &["NOTSET", "VALID"])?;
        let (mut x, mut s) = self.picture(node, 0)?;
        let (k, numbers) = self.given(node, 1)?;
        let &[out, each, kh, kw] = k else { return bad(node, "not a flat kernel") };
        let [down, across] = node.wholes("strides", [1, 1])?;
        let [dd, da] = node.wholes("dilations", [1, 1])?;
        let pads = node.wholes("pads", [0; 4])?;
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
        let (kernel, added) = (self.plan.weight(k, numbers.to_vec())?, self.plan.weight(&[1, out, 1, 1], added)?);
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
        let turned = (0..many).flat_map(|m| (0..each).map(move |e| numbers[(e * out + m % out) * side * side + m / out])).collect();
        self.plan.effort(&[s[2], s[3], many, each])?;
        let (kernel, added) = (self.plan.weight(&[many, each, 1, 1], turned)?, self.plan.weight(&[1, many, 1, 1], added.repeat(side * side))?);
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

    /// Over one dimension, which stays as one
    fn sum(&mut self, node: &Node) -> Said<Made> {
        let x = self.made(node, 0)?;
        let r = x.shape.len();
        let axes = if self.has(node, 1) { self.whole(node, 1)? } else { node.wholes::<1>("axes", [r as i64])?.to_vec() };
        let &[axis] = axes.as_slice() else { return bad(node, "more than one dimension") };
        let axis = usize::try_from(if axis < 0 { axis + r as i64 } else { axis }).ok().filter(|a| *a < r);
        let Some(axis) = axis.filter(|_| node.attributes.get("keepdims").is_none_or(|k| *k == Attribute::Whole(1))) else { return bad(node, "axis") };
        // ggml sums its fastest dimension: the two change places, and back
        let mut p = [0, 1, 2, 3, 0, 0, 0, 0];
        p.swap(0, r - 1 - axis);
        let mut shape = x.shape.clone();
        shape.swap(axis, r - 1);
        let y = self.plan.step(Op::Turn, &[&x], p, shape.clone())?;
        shape[r - 1] = 1;
        let y = self.plan.step(Op::Sum, &[&y], P, shape.clone())?;
        shape.swap(axis, r - 1);
        self.plan.step(Op::Turn, &[&y], p, shape)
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
        self.plan.step(Op::Clip, &[&x], [i64::from(least.to_bits()), i64::from(most.to_bits()), 0, 0, 0, 0, 0, 0], x.shape.clone())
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
        if let (Value::Made(x), Value::Given(t)) | (Value::Given(t), Value::Made(x)) = (a, b) {
            if let Some(n) = channel(t, &x) {
                let nought = vec![0.0; n.len()];
                let by = match op {
                    Op::Mul => (n, nought),
                    _ => (vec![1.0; nought.len()], n),
                };
                let name = if matches!(self.get(node, 0)?, Value::Made(_)) { &node.from[0] } else { &node.from[1] };
                return self.scaled(name, x, by.0, by.1);
            }
        }
        let (a, b) = (self.made(node, 0)?, self.made(node, 1)?);
        // the larger first: ggml repeats the second
        let (a, b) = if count(&a.shape) >= count(&b.shape) { (a, b) } else { (b, a) };
        if ne(&a.shape).iter().zip(ne(&b.shape)).any(|(a, b)| a % b != 0 || (b != 1 && b != *a)) {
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
        if to.len() > 4 || node.whole("allowzero", 0)? != 0 {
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
        // ggml asks where each of its dimensions goes, counted from the fastest
        let mut p = [0, 1, 2, 3, 0, 0, 0, 0];
        for (to, from) in perm.iter().enumerate() {
            p[r - 1 - from] = (r - 1 - to) as i64;
        }
        let shape = perm.iter().map(|d| x.shape[*d]).collect();
        self.plan.step(Op::Turn, &[&x], p, shape)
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
        if !(0..r).contains(&axis) {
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
        let (shape, numbers) = self.given(node, 1)?;
        let (&[a, b], &[1, wide]) = (shape, x.shape.as_slice()) else { return bad(node, "its shapes") };
        let gemm = node.op == "Gemm";
        let turned = gemm && node.whole("transB", 0)? == 1;
        if gemm && (node.whole("transA", 0)? != 0 || node.real("alpha", 1.0)? != 1.0 || node.real("beta", 1.0)? != 1.0) {
            return bad(node, "its numbers");
        }
        let (out, into) = if turned { (a, b) } else { (b, a) };
        if into != wide || out == 0 {
            return bad(node, "its shapes");
        }
        let rows = if turned { numbers.to_vec() } else { (0..out).flat_map(|o| (0..into).map(move |i| numbers[i * out + o])).collect() };
        self.plan.effort(&[out, into])?;
        let matrix = self.plan.weight(&[out, into], rows)?;
        let added = if gemm && self.has(node, 2) { self.channels(node, 2, out)? } else { vec![0.0; out] };
        let added = self.plan.weight(&[1, out], added)?;
        self.plan.step(Op::Full, &[&x, &matrix, &added], P, vec![1, out])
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
            "Sub" => {
                let x = self.made(node, 0)?;
                let c = *x.shape.get(1).ok_or("not a picture")?;
                let less = self.channels(node, 1, c)?.iter().map(|v| -v).collect();
                self.scaled(&node.from[0], x, vec![1.0; c], less)?
            }
            "MaxPool" | "AveragePool" => {
                let (x, s) = self.picture(node, 0)?;
                node.is("auto_pad", &["NOTSET", "VALID"])?;
                let [kh, kw] = node.wholes("kernel_shape", [0, 0])?;
                let [down, across] = node.wholes("strides", [1, 1])?;
                if node.wholes("pads", [0; 4])? != [0; 4] || node.wholes("dilations", [1, 1])? != [1, 1] || node.whole("ceil_mode", 0)? != 0
                    || ![kh, kw, down, across].iter().all(|v| (1..=64).contains(v)) || s[2] < kh as usize || s[3] < kw as usize {
                    return bad(node, "its sizes");
                }
                let shape = vec![s[0], s[1], (s[2] - kh as usize) / down as usize + 1, (s[3] - kw as usize) / across as usize + 1];
                self.plan.step(Op::Pool, &[&x], [kw, kh, across, down, 0, 0, i64::from(node.op != "MaxPool"), 0], shape)?
            }
            "GlobalAveragePool" => {
                let (x, s) = self.picture(node, 0)?;
                let (h, w) = (s[2] as i64, s[3] as i64);
                self.plan.step(Op::Pool, &[&x], [w, h, w, h, 0, 0, 1, 0], vec![s[0], s[1], 1, 1])?
            }
            "ConvTranspose" => self.grow(node)?,
            "DepthToSpace" => self.depth(node)?,
            "ReduceSum" => self.sum(node)?,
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
            "Unsqueeze" | "Squeeze" | "Cast" => return Ok(Value::Whole(self.whole(node, 0)?)),
            "Slice" => {
                let all = self.whole(node, 0)?;
                let (from, to) = (self.whole(node, 1)?, self.whole(node, 2)?);
                let (&[from], &[to]) = (from.as_slice(), to.as_slice()) else { return bad(node, "its ends") };
                if self.has(node, 4) && self.whole(node, 4)? != [1] {
                    return bad(node, "its steps");
                }
                let end = |v: i64| (if v < 0 { v.saturating_add(all.len() as i64) } else { v }).clamp(0, all.len() as i64) as usize;
                return Ok(Value::Whole(all.get(end(from)..end(to)).unwrap_or(&[]).to_vec()));
            }
            _ => return bad(node, "not known"),
        };
        Ok(Value::Made(made))
    }
}

/// The steps for a picture of this shape, and which are the outputs
fn plan(file: &Graph, input: [usize; 4]) -> Said<(Plan, Vec<Made>)> {
    let [(name, wants)] = file.inputs.as_slice() else { return Err("the model wants more than a picture".into()) };
    if wants.len() != 4 || wants.iter().zip(input).skip(1).any(|(w, d)| w.is_some_and(|w| w != d)) || input[0] != 1 {
        return Err("the model wants a picture of another size".into());
    }
    let mut uses = HashMap::new();
    for n in file.nodes.iter().flat_map(|n| &n.from).chain(&file.outputs) {
        *uses.entry(n.as_str()).or_insert(0) += 1;
    }
    let mut plan = Plan::default();
    plan.room(&input)?;
    plan.things.push(Thing::Input(ne(&input)));
    let mut have: HashMap<&str, Value> = file.given.iter().map(|(n, t)| (n.as_str(), Value::Given(t))).collect();
    have.insert(name, Value::Made(Made { at: 0, shape: input.to_vec() }));
    let mut r = Reading { plan, have, uses, kernels: HashMap::new() };
    for node in &file.nodes {
        let made = r.node(node)?;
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

/// A network made ready for pictures of one size
pub struct Net {
    raw: *mut Raw,
    input: usize,
    out: Vec<(String, Vec<usize>)>,
    pub said: BTreeMap<String, String>,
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
    /// channels last, where the maker had them so)
    pub fn open(file: &Graph, input: [usize; 4], threads: u32) -> Result<Net, String> {
        if !cfg!(commonty_nets) {
            return Err("This device cannot run models.".into());
        }
        crate::processor()?;
        let (plan, out) = plan(file, input)?;
        // SAFETY: each pointer is of this call, and every number was checked by `plan`; the weights stay until `ready` has copied them
        unsafe {
            let raw = ce_net_open(threads as c_int, plan.things.len() as c_int);
            if raw.is_null() {
                return Err("the engine did not start".into());
            }
            let net = Net {
                raw,
                input: input.iter().product(),
                out: file.outputs.iter().cloned().zip(out.iter().map(|m| m.shape.clone())).collect(),
                said: file.said.clone(),
            };
            for thing in &plan.things {
                let at = match thing {
                    Thing::Input(ne) => ce_net_input(raw, ne.as_ptr()),
                    Thing::Weight { ne, numbers } => ce_net_weight(raw, numbers.as_ptr(), ne.as_ptr()),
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
            let fits = |(i, (_, shape)): (usize, &(String, Vec<usize>))| ce_net_size(raw, i as c_int) == count(shape).unwrap_or(0) as i64;
            if !net.out.iter().enumerate().all(fits) {
                return Err("the engine did not take the model".into());
            }
            Ok(net)
        }
    }

    pub fn run(&mut self, input: &[f32]) -> Result<Vec<Out>, String> {
        if input.len() != self.input {
            return Err("a picture of another size".into());
        }
        // SAFETY: as long as the input was made for, and each output as long as `open` found it
        unsafe {
            if ce_net_run(self.raw, input.as_ptr()) != 0 {
                return Err("the engine failed".into());
            }
            let read = |(i, (name, shape)): (usize, &(String, Vec<usize>))| {
                let mut v = vec![0.0; shape.iter().product()];
                ce_net_read(self.raw, i as c_int, v.as_mut_ptr());
                (name.clone(), shape.clone(), v)
            };
            Ok(self.out.iter().enumerate().map(read).collect())
        }
    }
}
