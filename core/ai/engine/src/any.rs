//! A small network run from its makers' own file (`onnx`): each step of it as one or a few of ggml's (native/shim_any.cpp).
//! The steps are those of the networks that read text in pictures; a file with another is refused by that step's name.
//!
//! A picture's numbers lie channels first, all of one point together: a convolution of one point is then a product of
//! matrices. `Val` remembers how its numbers lie, so that a step which only renames dimensions moves nothing.
use crate::form::{self, Const, Data, Graph, Node};
use crate::onnx;
use crate::{ce_any_begin, ce_any_close, ce_any_op, ce_any_open, ce_any_run, ce_any_weight, Raw};
use std::collections::{HashMap, HashSet};
use std::ffi::c_int;
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::Arc;

/// As shim_any.cpp numbers them
#[derive(Clone, Copy)]
enum Op { Add, Sub, Mul, Div, MatMul, Relu, Sigmoid, Gelu, Sqr, Sqrt, Softmax, Mean, Scale, Clamp, Permute, Reshape, Slice, Concat, Repeat, Conv, Each, Most, Average }

/// Numbers in the graph: their dimensions as the model's file has them, and these from the closest in memory to the furthest
#[derive(Clone)]
struct Val {
    shape: Vec<usize>,
    order: Vec<usize>,
    at: *mut Raw,
}

pub struct Net {
    raw: *mut Raw,
    graph: Graph,
    /// the weights the engine has, by name and order
    weights: HashMap<(String, Vec<usize>), *mut Raw>,
    /// not 0: what runs is to be given up. The engine reads it while it runs
    hurry: Arc<AtomicI32>,
}

// SAFETY: one net is used from one thread at a time (`&mut self`), and may move
unsafe impl Send for Net {}

/// What came out, in the order of its dimensions, the last the closest together
pub struct Out {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

/// The dimensions as they lie in a file
fn plain(rank: usize) -> Vec<usize> {
    (0..rank).rev().collect()
}

/// Channels the engine writes at once (WIDE in shim_any.cpp)
const WIDE: usize = 16;
/// A picture (one of several, channels, height, width) with its channels together
const POINTS: [usize; 4] = [1, 3, 2, 0];
/// and with its rows together, as it is given
const ROWS: [usize; 4] = [3, 2, 1, 0];

/// The four sizes the engine gives something of this shape; longer shapes lose dimensions of one
fn sizes(shape: &[usize], order: &[usize]) -> Result<[usize; 4], String> {
    let mut ne: Vec<usize> = order.iter().map(|a| shape[*a]).collect();
    while ne.len() > 4 {
        let one = ne.iter().position(|n| *n == 1).ok_or("the model works on more than four dimensions")?;
        ne.remove(one);
    }
    ne.resize(4, 1);
    Ok([ne[0], ne[1], ne[2], ne[3]])
}

/// Which dimensions lie where, without those of one, which lie anywhere
fn real(shape: &[usize], order: &[usize]) -> Vec<usize> {
    order.iter().copied().filter(|a| shape[*a] != 1).collect()
}

fn index(axis: i64, rank: usize) -> Result<usize, String> {
    let i = if axis < 0 { axis + rank as i64 } else { axis };
    usize::try_from(i).ok().filter(|i| *i < rank).ok_or_else(|| "the model names a dimension that is not there".into())
}

fn size_of(data: &Data) -> usize {
    match data {
        Data::F(d) => d.len(),
        Data::I(d) => d.len(),
    }
}

impl Const {
    fn ints(&self) -> Result<&[i64], String> {
        if let Data::I(v) = &self.data { Ok(v) } else { Err("the model has a fraction where a size belongs".into()) }
    }

    fn floats(&self) -> Vec<f32> {
        match &self.data {
            Data::F(v) => v.to_vec(),
            Data::I(v) => v.iter().map(|i| *i as f32).collect(),
        }
    }

    fn one(&self) -> Option<f32> {
        (size_of(&self.data) == 1).then(|| self.floats()[0])
    }

    /// Its numbers with the dimensions of `order`, the closest first
    fn lie(&self, order: &[usize]) -> Vec<f32> {
        let from = self.floats();
        let mut step = vec![1; self.shape.len()];
        for a in (1..self.shape.len()).rev() {
            step[a - 1] = step[a] * self.shape[a];
        }
        let mut to = Vec::with_capacity(from.len());
        let mut at = vec![0; order.len()];
        for _ in 0..from.len() {
            to.push(from[order.iter().zip(&at).map(|(a, i)| step[*a] * i).sum::<usize>()]);
            for (a, i) in order.iter().zip(&mut at) {
                *i += 1;
                if *i < self.shape[*a] {
                    break;
                }
                *i = 0;
            }
        }
        to
    }
}

/// The shape `want` means for `n` numbers of `shape`: 0 is as it was, -1 what is left
fn reshaped(shape: &[usize], want: &[i64]) -> Result<Vec<usize>, String> {
    let bad = || "the model arranges its numbers in a shape they do not fit".to_string();
    let n: usize = shape.iter().product();
    let mut out = Vec::new();
    for (i, w) in want.iter().enumerate() {
        out.push(match *w {
            0 => *shape.get(i).ok_or_else(bad)?,
            -1 => 0,
            w => usize::try_from(w).map_err(|_| bad())?,
        });
    }
    let known = out.iter().filter(|d| **d != 0).try_fold(1usize, |n, d| n.checked_mul(*d)).filter(|k| *k > 0).ok_or_else(bad)?;
    match out.iter().filter(|d| **d == 0).count() {
        0 if known == n => Ok(out),
        1 if n.is_multiple_of(known) => {
            out.iter_mut().filter(|d| **d == 0).for_each(|d| *d = n / known);
            Ok(out)
        }
        _ => Err(bad()),
    }
}

fn from_to(at: i64, size: usize) -> usize {
    (if at < 0 { at + size as i64 } else { at }).clamp(0, size as i64) as usize
}

/// A model says its GELU in five steps, and the engine has it as one: `x * (1 + erf(x / sqrt 2)) / 2`
fn gelus(g: &mut Graph) {
    let mut users: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, n) in g.nodes.iter().enumerate() {
        n.inputs.iter().for_each(|x| users.entry(x).or_default().push(i));
    }
    let only = |name: &str| match users.get(name).map(Vec::as_slice) {
        Some([one]) if name != g.output => Some(*one),
        _ => None,
    };
    // the other side of a step one side of which is `name`, and a number where it is one
    let other = |n: &Node, name: &str| (n.inputs.len() == 2).then(|| n.inputs[usize::from(n.inputs[0] == name)].clone());
    let about = |name: Option<String>, is: f32| name.and_then(|n| g.consts.get(&n)?.one()).is_some_and(|f| (f - is).abs() < 1e-4);
    let mut found = Vec::new();
    for (i, div) in g.nodes.iter().enumerate().filter(|(_, n)| n.op == "Div") {
        let run = || {
            let x = &div.inputs[0];
            let erf = only(&div.outputs[0]).filter(|e| g.nodes[*e].op == "Erf")?;
            let add = only(&g.nodes[erf].outputs[0]).filter(|a| g.nodes[*a].op == "Add")?;
            let mul = only(&g.nodes[add].outputs[0]).filter(|m| g.nodes[*m].op == "Mul")?;
            let half = only(&g.nodes[mul].outputs[0]).filter(|m| g.nodes[*m].op == "Mul")?;
            let fits = about(other(div, x), std::f32::consts::SQRT_2)
                && about(other(&g.nodes[add], &g.nodes[erf].outputs[0]), 1.0)
                && other(&g.nodes[mul], &g.nodes[add].outputs[0]).as_ref() == Some(x)
                && about(other(&g.nodes[half], &g.nodes[mul].outputs[0]), 0.5);
            fits.then(|| (half, [i, erf, add, mul], x.clone()))
        };
        found.extend(run());
    }
    let mut gone = HashSet::new();
    for (last, before, x) in found {
        gone.extend(before);
        g.nodes[last].op = "Gelu".into();
        g.nodes[last].inputs = vec![x];
    }
    let mut i = 0;
    g.nodes.retain(|_| { i += 1; !gone.contains(&(i - 1)) });
}

/// What follows a convolution or a product of matrices is done to each number as it is made: the number added to each
/// channel, and one RELU or GELU
fn joined(g: &mut Graph) {
    for (kind, channel) in [("Conv", 1), ("MatMul", usize::MAX)] {
        let mut i = 0;
        while i < g.nodes.len() {
            let after = |g: &Graph| {
                let out = &g.nodes[i].outputs[0];
                let mut users = (i + 1..g.nodes.len()).filter(|k| g.nodes[*k].inputs.contains(out));
                users.next().filter(|_| users.next().is_none() && *out != g.output)
            };
            let weights = g.nodes[i].inputs.get(1).and_then(|w| g.consts.get(w)).map(|w| w.shape.clone());
            if let Some(w) = weights.filter(|_| g.nodes[i].op == kind) {
                let channels = if channel == 1 { w[0] } else { w[w.len() - 1] };
                if let Some(k) = after(g).filter(|k| g.nodes[i].inputs.len() == 2 && g.nodes[*k].op == "Add") {
                    let plus = g.nodes[k].inputs.iter().find(|p| **p != g.nodes[i].outputs[0]).cloned();
                    let fits = |c: &Const| size_of(&c.data) == channels && if channel == 1 { c.shape.len() == 4 && c.shape[1] == channels } else { c.shape.last() == Some(&channels) };
                    if let Some(p) = plus.filter(|p| g.consts.get(p).is_some_and(fits)) {
                        g.nodes[i].inputs.push(p);
                        g.nodes[i].outputs = g.nodes.remove(k).outputs;
                    }
                }
                if let Some(k) = after(g).filter(|k| matches!(g.nodes[*k].op.as_str(), "Relu" | "Gelu")) {
                    let then = if g.nodes[k].op == "Relu" { 1 } else { 2 };
                    g.nodes[i].attributes.insert(THEN.into(), form::Attribute::I(then));
                    g.nodes[i].outputs = g.nodes.remove(k).outputs;
                }
            }
            i += 1;
        }
    }
}

/// The setting `joined` gives a step: 1 a RELU, 2 a GELU
const THEN: &str = "then";

/// Steps that hand on what they are given: whoever takes theirs takes that itself
fn handed_on(g: &mut Graph) {
    let mut is: HashMap<String, String> = HashMap::new();
    g.nodes.retain(|n| {
        let hands_on = matches!(n.op.as_str(), "Identity" | "Dropout" | "Cast") && n.outputs[0] != g.output && n.inputs.first().is_some_and(|i| !g.consts.contains_key(i));
        if hands_on {
            let from = is.get(&n.inputs[0]).unwrap_or(&n.inputs[0]).clone();
            is.insert(n.outputs[0].clone(), from);
        }
        !hands_on
    });
    for i in g.nodes.iter_mut().flat_map(|n| &mut n.inputs) {
        if let Some(from) = is.get(i) {
            i.clone_from(from);
        }
    }
}

/// What a name stands for while the graph is built
#[derive(Clone)]
enum Is {
    Known(Const),
    Made(Val),
}

impl Net {
    /// The network in the ONNX file at `path`
    pub fn open(path: &Path, threads: usize, hurry: Arc<AtomicI32>) -> Result<Net, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        Net::of(&bytes, threads, hurry)
    }

    pub fn of(bytes: &[u8], threads: usize, hurry: Arc<AtomicI32>) -> Result<Net, String> {
        let mut graph = form::of(onnx::read(bytes)?)?;
        handed_on(&mut graph);
        gelus(&mut graph);
        joined(&mut graph);
        // SAFETY: the net keeps `hurry` as long as the engine may read it
        let raw = unsafe { ce_any_open(threads.clamp(1, 64) as c_int, hurry.as_ptr()) };
        if raw.is_null() {
            return Err("the engine could not start".into());
        }
        Ok(Net { raw, graph, weights: HashMap::new(), hurry })
    }

    /// Runs it on `input` (one or several, channels, height, width, as the file has them, the last the closest together).
    /// None: `hurry` ended it
    pub fn run(&mut self, shape: [usize; 4], input: &[f32]) -> Result<Option<Out>, String> {
        if shape.contains(&0) || input.len() != shape.iter().product::<usize>() {
            return Err("not a picture".into());
        }
        if self.hurry.load(Relaxed) != 0 {
            return Ok(None);
        }
        let ne = sizes(&shape, &ROWS)?;
        // SAFETY: the net is open; four sizes
        let at = made(unsafe { ce_any_begin(self.raw, ne.map(|n| n as i64).as_ptr()) })?;
        let given = Val { shape: shape.to_vec(), order: ROWS.to_vec(), at };
        let graph = std::mem::take(&mut self.graph);
        let out = Build { net: self, graph: &graph, is: HashMap::new() }.all(given.clone());
        self.graph = graph;
        let out = out?;
        let mut data = vec![0f32; out.shape.iter().product()];
        // SAFETY: both are of the newest graph; `input` and `data` hold as many numbers as they do
        let rc = unsafe { ce_any_run(self.raw, given.at, input.as_ptr(), out.at, data.as_mut_ptr()) };
        match rc {
            0 => Ok(Some(Out { shape: out.shape, data })),
            1 => Ok(None),
            _ => Err("the engine failed".into()),
        }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        // SAFETY: opened once, closed once
        unsafe { ce_any_close(self.raw) }
    }
}

fn made(at: *mut Raw) -> Result<*mut Raw, String> {
    if at.is_null() { Err("the model needs more memory than there is".into()) } else { Ok(at) }
}

struct Build<'a> {
    net: &'a mut Net,
    graph: &'a Graph,
    is: HashMap<String, Is>,
}

impl Build<'_> {
    fn all(mut self, input: Val) -> Result<Val, String> {
        self.is.insert(self.graph.input.clone(), Is::Made(input));
        let graph = self.graph;
        for n in &graph.nodes {
            let out = match self.known(n)? {
                Some(c) => Is::Known(c),
                None => Is::Made(self.step(n).map_err(|e| format!("{} ({}): {e}", n.op, n.outputs[0]))?),
            };
            self.is.insert(n.outputs[0].clone(), out);
        }
        let out = self.val(&graph.output)?;
        let order = plain(out.shape.len());
        self.lying(&out, &order)
    }

    fn get(&self, name: &str) -> Result<Is, String> {
        if let Some(is) = self.is.get(name) {
            return Ok(is.clone());
        }
        self.graph.consts.get(name).cloned().map(Is::Known).ok_or_else(|| "the model uses what it never made".into())
    }

    fn input(&self, n: &Node, i: usize) -> Result<Option<Is>, String> {
        n.inputs.get(i).filter(|s| !s.is_empty()).map(|s| self.get(s)).transpose()
    }

    fn constant(&self, n: &Node, i: usize) -> Result<Option<Const>, String> {
        match self.input(n, i)? {
            Some(Is::Known(c)) => Ok(Some(c)),
            Some(Is::Made(_)) => Err("the model makes up its own weights".into()),
            None => Ok(None),
        }
    }

    fn shape(&self, n: &Node, i: usize) -> Result<Vec<usize>, String> {
        Ok(match self.input(n, i)?.ok_or("an input is missing")? {
            Is::Known(c) => c.shape,
            Is::Made(v) => v.shape,
        })
    }

    /// What needs no picture to be known: sizes, mostly
    fn known(&self, n: &Node) -> Result<Option<Const>, String> {
        if n.op == "Shape" {
            let s = self.shape(n, 0)?;
            return Ok(Some(Const { shape: vec![s.len()], data: Data::I(s.iter().map(|d| *d as i64).collect()) }));
        }
        let mut of = Vec::new();
        for i in 0..n.inputs.len() {
            match self.input(n, i)? {
                Some(Is::Known(c)) => of.push(c),
                Some(Is::Made(_)) => return Ok(None),
                None => {}
            }
        }
        let Some(first) = of.first() else { return Ok(None) };
        let with = |shape: Vec<usize>| Some(Const { shape, data: first.data.clone() });
        let axes = || n.ints("axes").map(<[i64]>::to_vec).or_else(|| of.get(1)?.ints().ok().map(<[i64]>::to_vec));
        Ok(match n.op.as_str() {
            "Identity" | "Cast" => with(first.shape.clone()),
            "Reshape" => with(reshaped(&first.shape, of.get(1).ok_or("no shape")?.ints()?)?),
            "Squeeze" => with(squeezed(&first.shape, axes().as_deref())?),
            "Unsqueeze" => with(unsqueezed(&first.shape, &axes().unwrap_or_default())?),
            "Slice" if first.shape.len() == 1 => {
                let (from, to) = (of.get(1).ok_or("no start")?.ints()?, of.get(2).ok_or("no end")?.ints()?);
                let all = first.ints()?;
                let (from, to) = (from_to(*from.first().ok_or("no start")?, all.len()), from_to(*to.first().ok_or("no end")?, all.len()));
                let part = all.get(from..to).unwrap_or_default().to_vec();
                Some(Const { shape: vec![part.len()], data: Data::I(part) })
            }
            "Concat" if matches!(first.data, Data::I(_)) => {
                let all = of.iter().map(|c| c.ints()).collect::<Result<Vec<_>, _>>()?.concat();
                Some(Const { shape: vec![all.len()], data: Data::I(all) })
            }
            _ => None,
        })
    }

    /// The numbers of `name`, a weight among them lying as the file has it
    fn val(&mut self, name: &str) -> Result<Val, String> {
        match self.get(name)? {
            Is::Made(v) => Ok(v),
            Is::Known(c) => self.weight(name, &c, &plain(c.shape.len())),
        }
    }

    /// `c` in the engine, once for each order it is needed in
    fn weight(&mut self, name: &str, c: &Const, order: &[usize]) -> Result<Val, String> {
        let key = (name.to_string(), order.to_vec());
        let at = match self.net.weights.get(&key) {
            Some(at) => *at,
            None => {
                let (ne, data) = (sizes(&c.shape, order)?, c.lie(order));
                // SAFETY: the net is open; `data` has as many numbers as the four sizes say
                let at = made(unsafe { ce_any_weight(self.net.raw, ne.map(|n| n as i64).as_ptr(), data.as_ptr()) })?;
                self.net.weights.insert(key, at);
                at
            }
        };
        Ok(Val { shape: c.shape.clone(), order: order.to_vec(), at })
    }

    fn op(&mut self, op: Op, a: *mut Raw, b: Option<*mut Raw>, i: &[usize], f: [f32; 2]) -> Result<*mut Raw, String> {
        let mut all = [0i64; 12];
        all.iter_mut().zip(i).for_each(|(a, i)| *a = *i as i64);
        // SAFETY: what is given is of this net's newest graph or its weights, and its shapes were checked
        made(unsafe { ce_any_op(self.net.raw, op as c_int, a, b.unwrap_or(std::ptr::null_mut()), all.as_ptr(), f.as_ptr()) })
    }

    /// The same shape and order as `v`, by one step of its own
    fn each(&mut self, op: Op, v: &Val, f: [f32; 2]) -> Result<Val, String> {
        Ok(Val { at: self.op(op, v.at, None, &[], f)?, ..v.clone() })
    }

    fn sized(&mut self, at: *mut Raw, ne: [usize; 4]) -> Result<*mut Raw, String> {
        self.op(Op::Reshape, at, None, &ne, [0.0; 2])
    }

    /// The same numbers by other names of their dimensions
    fn renamed(&mut self, v: &Val, shape: Vec<usize>, order: Vec<usize>) -> Result<Val, String> {
        let (was, ne) = (sizes(&v.shape, &v.order)?, sizes(&shape, &order)?);
        let at = if was == ne { v.at } else { self.sized(v.at, ne)? };
        Ok(Val { shape, order, at })
    }

    /// `v` lying in `order`
    fn lying(&mut self, v: &Val, order: &[usize]) -> Result<Val, String> {
        let (has, wants) = (real(&v.shape, &v.order), real(&v.shape, order));
        let mut at = v.at;
        if has != wants {
            if has.len() > 4 {
                return Err("more than four dimensions to move".into());
            }
            let mut ne = [1; 4];
            let mut to = [0, 1, 2, 3];
            for (i, a) in has.iter().enumerate() {
                ne[i] = v.shape[*a];
                to[i] = wants.iter().position(|w| w == a).unwrap_or(i);
            }
            at = self.sized(at, ne)?;
            at = self.op(Op::Permute, at, None, &to, [0.0; 2])?;
        }
        let at = self.sized(at, sizes(&v.shape, order)?)?;
        Ok(Val { shape: v.shape.clone(), order: order.to_vec(), at })
    }

    fn step(&mut self, n: &Node) -> Result<Val, String> {
        match n.op.as_str() {
            "Conv" => self.conv(n),
            "ConvTranspose" => self.spread(n),
            "Add" | "Sub" | "Mul" | "Div" => self.both(n),
            "MatMul" => self.product(n),
            "Relu" => self.one(n, Op::Relu, [0.0; 2]),
            "Sigmoid" => self.one(n, Op::Sigmoid, [0.0; 2]),
            "Gelu" => self.one(n, Op::Gelu, [0.0; 2]),
            "Sqrt" => self.one(n, Op::Sqrt, [0.0; 2]),
            "Identity" | "Cast" | "Dropout" => self.val(&n.inputs[0]),
            "Pow" => match self.constant(n, 1)?.and_then(|c| c.one()) {
                Some(2.0) => self.one(n, Op::Sqr, [0.0; 2]),
                _ => Err("a power other than two".into()),
            },
            "HardSigmoid" => {
                let v = self.one(n, Op::Scale, [n.float("alpha", 0.2), n.float("beta", 0.5)])?;
                self.each(Op::Clamp, &v, [0.0, 1.0])
            }
            "Softmax" => {
                let v = self.val(&n.inputs[0])?;
                let rank = v.shape.len();
                if index(n.int("axis", -1), rank)? != rank - 1 {
                    return Err("not over the last dimension".into());
                }
                let v = self.lying(&v, &plain(rank))?;
                self.each(Op::Softmax, &v, [0.0; 2])
            }
            "BatchNormalization" => self.normal(n),
            "GlobalAveragePool" => self.mean(n, &[2, 3]),
            "ReduceMean" => {
                let axes = match n.ints("axes") {
                    Some(a) => a.to_vec(),
                    None => self.constant(n, 1)?.ok_or("over everything")?.ints()?.to_vec(),
                };
                if n.int("keepdims", 1) != 1 {
                    return Err("dimensions dropped".into());
                }
                self.mean(n, &axes)
            }
            "MaxPool" | "AveragePool" => self.pool(n),
            "Resize" => self.larger(n),
            "Concat" => {
                let first = self.val(&n.inputs[0])?;
                let axis = index(n.int("axis", 0), first.shape.len())?;
                let mut all = first.clone();
                for name in &n.inputs[1..] {
                    let v = self.val(name)?;
                    if v.shape.len() != all.shape.len() || (0..v.shape.len()).any(|a| a != axis && v.shape[a] != all.shape[a]) {
                        return Err("sizes that do not go together".into());
                    }
                    let v = self.lying(&v, &all.order.clone())?;
                    let place = all.order.iter().position(|a| *a == axis).unwrap_or(0);
                    if all.order.len() > 4 {
                        return Err("more than four dimensions".into());
                    }
                    all.at = self.op(Op::Concat, all.at, Some(v.at), &[place], [0.0; 2])?;
                    all.shape[axis] += v.shape[axis];
                }
                Ok(all)
            }
            "Transpose" => {
                let v = self.val(&n.inputs[0])?;
                let rank = v.shape.len();
                let to = match n.ints("perm") {
                    Some(p) => p.iter().map(|a| index(*a, rank)).collect::<Result<Vec<_>, _>>()?,
                    None => plain(rank),
                };
                if to.len() != rank || (0..rank).any(|a| !to.contains(&a)) {
                    return Err("not every dimension once".into());
                }
                let shape = to.iter().map(|a| v.shape[*a]).collect();
                let order = v.order.iter().filter_map(|a| to.iter().position(|t| t == a)).collect();
                self.renamed(&v, shape, order)
            }
            "Reshape" => {
                let v = self.val(&n.inputs[0])?;
                let shape = reshaped(&v.shape, self.constant(n, 1)?.ok_or("no shape")?.ints()?)?;
                let v = self.lying(&v, &plain(v.shape.len()))?;
                let order = plain(shape.len());
                self.renamed(&v, shape, order)
            }
            "Squeeze" | "Unsqueeze" => {
                let v = self.val(&n.inputs[0])?;
                let axes = match n.ints("axes") {
                    Some(a) => Some(a.to_vec()),
                    None => self.constant(n, 1)?.map(|c| c.ints().map(<[i64]>::to_vec)).transpose()?,
                };
                let shape = if n.op == "Squeeze" { squeezed(&v.shape, axes.as_deref())? } else { unsqueezed(&v.shape, &axes.unwrap_or_default())? };
                // the dimensions that are more than one keep their places
                let (was, is): (Vec<_>, Vec<_>) = ((0..v.shape.len()).filter(|a| v.shape[*a] != 1).collect(), (0..shape.len()).filter(|a| shape[*a] != 1).collect());
                let mut order: Vec<usize> = real(&v.shape, &v.order).iter().filter_map(|a| is.get(was.iter().position(|w| w == a)?).copied()).collect();
                order.extend((0..shape.len()).filter(|a| shape[*a] == 1));
                self.renamed(&v, shape, order)
            }
            "Slice" => self.part(n),
            _ => Err("the engine does not know this step".into()),
        }
    }

    fn one(&mut self, n: &Node, op: Op, f: [f32; 2]) -> Result<Val, String> {
        let v = self.val(&n.inputs[0])?;
        self.each(op, &v, f)
    }

    /// Two that are added or multiplied, the smaller one repeated over the larger
    fn both(&mut self, n: &Node) -> Result<Val, String> {
        let [a, b] = &n.inputs[..] else { return Err("not two".into()) };
        let one = |s: &Self, name: &str| match s.get(name) {
            Ok(Is::Known(c)) => c.one(),
            _ => None,
        };
        // with a number
        if let Some(f) = one(self, b) {
            let by = match n.op.as_str() {
                "Add" => [1.0, f],
                "Sub" => [1.0, -f],
                "Mul" => [f, 0.0],
                _ => [1.0 / f, 0.0],
            };
            let v = self.val(a)?;
            return self.each(Op::Scale, &v, by);
        }
        let (op, swap) = match n.op.as_str() {
            "Add" => (Op::Add, true),
            "Mul" => (Op::Mul, true),
            "Sub" => (Op::Sub, false),
            _ => (Op::Div, false),
        };
        let larger = |x: &[usize], y: &[usize]| (0..y.len()).all(|i| x.len() > i && (y[y.len() - 1 - i] == 1 || y[y.len() - 1 - i] == x[x.len() - 1 - i]));
        let (x, y) = (self.shape(n, 0)?, self.shape(n, 1)?);
        let (a, b) = if larger(&x, &y) { (a, b) } else if swap && larger(&y, &x) { (b, a) } else { return Err("sizes that do not go together".into()) };
        let a = self.val(a)?;
        if a.order.len() > 4 {
            return Err("more than four dimensions".into());
        }
        let widened = |shape: &[usize]| [vec![1; a.shape.len() - shape.len()], shape.to_vec()].concat();
        let b = match self.get(b)? {
            Is::Known(c) => {
                let c = Const { shape: widened(&c.shape), data: c.data };
                self.weight(b, &c, &a.order)?
            }
            Is::Made(v) => {
                let more = a.shape.len() - v.shape.len();
                let order = v.order.iter().map(|o| o + more).chain(0..more).collect();
                let v = self.renamed(&v, widened(&v.shape), order)?;
                self.lying(&v, &a.order)?
            }
        };
        let at = self.op(op, a.at, Some(b.at), &[], [0.0; 2])?;
        Ok(Val { at, ..a })
    }

    fn product(&mut self, n: &Node) -> Result<Val, String> {
        let a = self.val(&n.inputs[0])?;
        let (rank, name) = (a.shape.len(), &n.inputs[1]);
        let b = self.get(name)?;
        let shape = self.shape(n, 1)?;
        let m = shape.len();
        // one matrix for all, or as many as there are on the left
        let fits = rank >= 2 && rank <= 4 && m >= 2 && m <= rank && shape[m - 2] == a.shape[rank - 1] && (shape[..m - 2].iter().all(|d| *d == 1) || shape[..m - 2] == a.shape[..rank - 2]);
        if !fits {
            return Err("sizes that do not go together".into());
        }
        // one matrix for all: each row by itself
        if let (Is::Known(c), true) = (&b, m == 2) {
            let (a, out) = (self.lying(&a, &plain(rank))?, shape[1]);
            let rows = a.shape[..rank - 1].iter().product();
            let x = self.sized(a.at, [shape[0], rows, 1, 1])?;
            let turned = || Const { shape: vec![shape[1], shape[0], 1, 1], data: Data::F(c.lie(&[0, 1]).into()) };
            let at = self.look(n, Op::Conv, x, turned, &Window { out, size: [1, rows], kernel: [1, 1], ..Default::default() })?;
            let mut shape = a.shape.clone();
            shape[rank - 1] = out;
            let at = self.sized(at, sizes(&shape, &a.order)?)?;
            return Ok(Val { shape, order: a.order, at });
        }
        // the rows of the left with the columns of the right
        let mut order = plain(m);
        order.swap(0, 1);
        let b = match b {
            Is::Known(c) => self.weight(name, &c, &order)?,
            Is::Made(v) => self.lying(&v, &order)?,
        };
        let a = self.lying(&a, &plain(rank))?;
        let at = self.op(Op::MatMul, b.at, Some(a.at), &[], [0.0; 2])?;
        let mut shape = a.shape.clone();
        shape[rank - 1] = b.shape[m - 1];
        Ok(Val { shape, order: a.order, at })
    }

    /// A picture, its channels together
    fn picture(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.val(&n.inputs[0])?;
        if v.shape.len() != 4 {
            return Err("not on a picture".into());
        }
        self.lying(&v, &POINTS)
    }

    /// How a step looks at a picture of `size` with a `kernel` so large
    fn window(n: &Node, size: &[usize], kernel: [usize; 2], out: usize) -> Result<Window, String> {
        let two = |name: &str| -> Result<[usize; 2], String> {
            match n.ints(name) {
                None => Ok([1, 1]),
                Some([a, b]) if (1..=64).contains(a) && (1..=64).contains(b) => Ok([*a as usize, *b as usize]),
                _ => Err(format!("{name} that do not fit")),
            }
        };
        let (step, apart) = (two("strides")?, two("dilations")?);
        let wide = |i: usize| (kernel[i] - 1) * apart[i] + 1;
        let (mut before, mut after) = ([0; 2], [0; 2]);
        match (n.text("auto_pad"), n.ints("pads")) {
            ("" | "NOTSET", None) | ("VALID", _) => {}
            ("" | "NOTSET", Some(p)) => {
                let p: Vec<usize> = p.iter().filter_map(|p| usize::try_from(*p).ok().filter(|p| *p <= 64)).collect();
                let [a, b, c, d] = p[..] else { return Err("edges that do not fit".into()) };
                (before, after) = ([a, b], [c, d]);
            }
            ("SAME_UPPER", _) => {
                for i in 0..2 {
                    let all = ((size[i].div_ceil(step[i]) - 1) * step[i] + wide(i)).saturating_sub(size[i]);
                    (before[i], after[i]) = (all / 2, all - all / 2);
                }
            }
            (other, _) => return Err(format!("edges made by {other}")),
        }
        if (0..2).any(|i| size[i] + before[i] + after[i] < wide(i) || kernel[i] > 1 << 12) {
            return Err("a picture smaller than what looks at it".into());
        }
        let size = [0, 1].map(|i| (size[i] + before[i] + after[i] - wide(i)) / step[i] + 1);
        Ok(Window { out, size, kernel, step, before, after, apart })
    }

    /// `x`, its channels together, looked at with `weights` (arranged for the engine the first time), and what is added to each channel (the step's third input)
    fn look(&mut self, n: &Node, op: Op, x: *mut Raw, weights: impl FnOnce() -> Const, w: &Window) -> Result<*mut Raw, String> {
        let key = (n.outputs[0].clone(), vec![usize::MAX]);
        if !self.net.weights.contains_key(&key) {
            let plus = self.constant(n, 2)?.map_or_else(|| vec![0.0; w.out], |c| c.floats());
            if plus.len() != w.out {
                return Err("sizes that do not go together".into());
            }
            let weights = weights();
            let data = if matches!(op, Op::Each) { [plus, weights.lie(&[0, 1, 3, 2])].concat() } else { packed(&weights, &plus) };
            let all = Const { shape: vec![data.len()], data: Data::F(data.into()) };
            let v = self.weight(&key.0, &all, &[0])?;
            self.net.weights.insert(key.clone(), v.at);
        }
        let weights = self.net.weights[&key];
        self.op(op, x, Some(weights), &w.all(n.int(THEN, 0) as usize), [0.0; 2])
    }

    fn conv(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.picture(n)?;
        let kernel = self.constant(n, 1)?.ok_or("no weights")?;
        let &[out, each, high, wide] = &kernel.shape[..] else { return Err("weights that are not a picture's".into()) };
        let (group, channels) = (n.int("group", 1) as usize, v.shape[1]);
        let w = Self::window(n, &v.shape[2..], [high, wide], out)?;
        let op = match (group, each) {
            (1, each) if each == channels => Op::Conv,
            (group, 1) if group == channels && out == channels => Op::Each,
            _ => return Err("channels in groups".into()),
        };
        let at = self.look(n, op, v.at, || kernel, &w)?;
        Ok(Val { shape: vec![v.shape[0], out, w.size[0], w.size[1]], order: POINTS.to_vec(), at })
    }

    /// Each point spread over a square of its own (a transposed convolution whose step is its size)
    fn spread(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.picture(n)?;
        let kernel = self.constant(n, 1)?.ok_or("no weights")?;
        let &[each, out, high, wide] = &kernel.shape[..] else { return Err("weights that are not a picture's".into()) };
        let w = Self::window(n, &[high, wide], [high, wide], out)?;
        if n.int("group", 1) != 1 || each != v.shape[1] || w.step != [high, wide] || w.before != [0, 0] || w.after != [0, 0] || w.apart != [1, 1] || n.ints("output_padding").is_some_and(|p| p.iter().any(|p| *p != 0)) {
            return Err("squares that overlap".into());
        }
        let (many, down, across) = (v.shape[0], v.shape[2], v.shape[3]);
        // as many channels as the square has numbers, each point by itself
        let square = || Const { shape: vec![out * wide * high, each, 1, 1], data: Data::F(kernel.lie(&[0, 1, 3, 2]).into()) };
        let x = self.sized(v.at, [each, many * down * across, 1, 1])?;
        let all = Window { out: out * wide * high, size: [1, many * down * across], kernel: [1, 1], ..Default::default() };
        let bare = Node { inputs: n.inputs[..2].to_vec(), ..n.clone() };
        let y = self.look(&bare, Op::Conv, x, square, &all)?;
        // channel and column of the square, its row, across, down: the row goes behind across
        let y = self.sized(y, [out * wide, high, across, down * many])?;
        let y = self.op(Op::Permute, y, None, &[0, 2, 1, 3], [0.0; 2])?;
        let shape = vec![many, out, down * high, across * wide];
        let at = self.sized(y, sizes(&shape, &POINTS)?)?;
        let v = Val { shape, order: POINTS.to_vec(), at };
        match self.constant(n, 2)? {
            Some(c) if size_of(&c.data) == out => {
                let b = self.weight(&n.inputs[2], &Const { shape: vec![1, out, 1, 1], data: c.data }, &POINTS)?;
                Ok(Val { at: self.op(Op::Add, v.at, Some(b.at), &[], [0.0; 2])?, ..v })
            }
            Some(_) => Err("sizes that do not go together".into()),
            None => Ok(v),
        }
    }

    fn normal(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.val(&n.inputs[0])?;
        let mut of = Vec::new();
        for i in 1..5 {
            of.push(self.constant(n, i)?.ok_or("no weights")?.floats());
        }
        let channels = *v.shape.get(1).filter(|_| v.shape.len() <= 4).ok_or("not on a picture")?;
        if of.iter().any(|f| f.len() != channels) {
            return Err("sizes that do not go together".into());
        }
        let small = n.float("epsilon", 1e-5);
        let times: Vec<f32> = (0..channels).map(|i| of[0][i] / (of[3][i] + small).sqrt()).collect();
        let plus: Vec<f32> = (0..channels).map(|i| of[1][i] - of[2][i] * times[i]).collect();
        let mut shape = vec![1; v.shape.len()];
        shape[1] = channels;
        let one = |data: Vec<f32>| Const { shape: shape.clone(), data: Data::F(data.into()) };
        let (times, plus) = (self.weight(&format!("{}*", n.outputs[0]), &one(times), &v.order)?, self.weight(&format!("{}+", n.outputs[0]), &one(plus), &v.order)?);
        let at = self.op(Op::Mul, v.at, Some(times.at), &[], [0.0; 2])?;
        Ok(Val { at: self.op(Op::Add, at, Some(plus.at), &[], [0.0; 2])?, ..v })
    }

    fn mean(&mut self, n: &Node, axes: &[i64]) -> Result<Val, String> {
        let v = self.val(&n.inputs[0])?;
        let rank = v.shape.len();
        let axes = axes.iter().map(|a| index(*a, rank)).collect::<Result<Vec<_>, _>>()?;
        if v.order == POINTS && axes == [2, 3] {
            let size = [v.shape[2], v.shape[3]];
            let w = Window { out: v.shape[1], size: [1, 1], kernel: size, ..Default::default() };
            return Ok(Val { at: self.op(Op::Average, v.at, None, &w.all(0), [0.0; 2])?, shape: vec![v.shape[0], v.shape[1], 1, 1], order: v.order });
        }
        // what is gone over lies closest, the rest as it was
        let (over, rest): (Vec<_>, Vec<_>) = v.order.iter().partition(|a| axes.contains(a));
        let order = [over.clone(), rest.clone()].concat();
        let x = self.lying(&v, &order)?;
        let count = |of: &[usize]| of.iter().map(|a| v.shape[*a]).product::<usize>();
        let flat = self.sized(x.at, [count(&over), count(&rest), 1, 1])?;
        let at = self.op(Op::Mean, flat, None, &[], [0.0; 2])?;
        let shape: Vec<usize> = (0..rank).map(|a| if axes.contains(&a) { 1 } else { v.shape[a] }).collect();
        let at = self.sized(at, sizes(&shape, &v.order)?)?;
        Ok(Val { shape, order: v.order, at })
    }

    fn pool(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.picture(n)?;
        let Some(&[high, wide]) = n.ints("kernel_shape") else { return Err("no size".into()) };
        if !(1..=64).contains(&high) || !(1..=64).contains(&wide) || n.int("ceil_mode", 0) != 0 {
            return Err("a size that does not fit".into());
        }
        let w = Self::window(n, &v.shape[2..], [high as usize, wide as usize], v.shape[1])?;
        // each point looks at one of the picture at least, and a mean is over what is there
        let edge = (0..2).any(|i| w.before[i] >= w.kernel[i] || w.after[i] >= w.kernel[i]);
        if edge || w.apart != [1, 1] || (n.op != "MaxPool" && n.int("count_include_pad", 0) != 0 && (w.before, w.after) != ([0, 0], [0, 0])) {
            return Err("edges that do not fit".into());
        }
        let at = self.op(if n.op == "MaxPool" { Op::Most } else { Op::Average }, v.at, None, &w.all(0), [0.0; 2])?;
        Ok(Val { shape: vec![v.shape[0], w.out, w.size[0], w.size[1]], order: POINTS.to_vec(), at })
    }

    /// Each point as often as it says, across and down
    fn larger(&mut self, n: &Node) -> Result<Val, String> {
        let v = self.picture(n)?;
        if n.text("mode") != "nearest" || n.text("coordinate_transformation_mode") != "asymmetric" || n.text("nearest_mode") != "floor" {
            return Err("points that are mixed".into());
        }
        let scales = self.constant(n, 2)?.filter(|c| c.shape != [0]).ok_or("no scale")?.floats();
        let whole = |f: f32| (f.fract() == 0.0 && (1.0..=64.0).contains(&f)).then_some(f as usize);
        let (down, across) = match scales[..] {
            [1.0, 1.0, d, a] => whole(d).zip(whole(a)).ok_or("a scale that is not whole")?,
            _ => return Err("a scale of something else".into()),
        };
        let [many, c, h, w] = v.shape[..] else { return Err("not on a picture".into()) };
        let x = self.sized(v.at, [c, 1, w, h * many])?;
        let x = self.op(Op::Repeat, x, None, &[c, across, w, h * many], [0.0; 2])?;
        let x = self.sized(x, [c * across * w, 1, h, many])?;
        let x = self.op(Op::Repeat, x, None, &[c * across * w, down, h, many], [0.0; 2])?;
        let shape = vec![many, c, h * down, w * across];
        let at = self.sized(x, sizes(&shape, &POINTS)?)?;
        Ok(Val { shape, order: POINTS.to_vec(), at })
    }

    fn part(&mut self, n: &Node) -> Result<Val, String> {
        let mut v = self.val(&n.inputs[0])?;
        let mut of = Vec::new();
        for i in 1..5 {
            of.push(self.constant(n, i)?.map(|c| c.ints().map(<[i64]>::to_vec)).transpose()?);
        }
        let (from, to) = (of[0].clone().ok_or("no start")?, of[1].clone().ok_or("no end")?);
        let axes = of[2].clone().unwrap_or_else(|| (0..from.len() as i64).collect());
        if of[3].as_ref().is_some_and(|s| s.iter().any(|s| *s != 1)) || from.len() != to.len() || from.len() != axes.len() {
            return Err("every other one".into());
        }
        for ((from, to), axis) in from.iter().zip(&to).zip(&axes) {
            let axis = index(*axis, v.shape.len())?;
            let (from, to) = (from_to(*from, v.shape[axis]), from_to(*to, v.shape[axis]));
            if to <= from {
                return Err("nothing of it".into());
            }
            if (from, to) == (0, v.shape[axis]) {
                continue;
            }
            // without the dimensions of one, so that there are four at most
            let lies = real(&v.shape, &v.order);
            let place = lies.iter().position(|a| *a == axis).ok_or("nothing of it")?;
            if lies.len() > 4 {
                return Err("more than four dimensions".into());
            }
            let mut ne = [1; 4];
            lies.iter().enumerate().for_each(|(i, a)| ne[i] = v.shape[*a]);
            let x = self.sized(v.at, ne)?;
            let x = self.op(Op::Slice, x, None, &[place, from, to - from], [0.0; 2])?;
            v.shape[axis] = to - from;
            v.at = self.sized(x, sizes(&v.shape, &v.order)?)?;
        }
        Ok(v)
    }
}

/// A step's look at a picture, down and across
struct Window {
    /// how many channels it gives
    out: usize,
    /// how large what it gives is
    size: [usize; 2],
    kernel: [usize; 2],
    step: [usize; 2],
    before: [usize; 2],
    after: [usize; 2],
    apart: [usize; 2],
}

impl Default for Window {
    fn default() -> Window {
        Window { out: 1, size: [1, 1], kernel: [1, 1], step: [1, 1], before: [0, 0], after: [0, 0], apart: [1, 1] }
    }
}

impl Window {
    /// As `Window` in shim_any.cpp
    fn all(&self, then: usize) -> [usize; 12] {
        let Window { out, size, kernel, step, before, apart, .. } = self;
        [*out, size[1], size[0], kernel[1], kernel[0], step[1], step[0], before[1], before[0], apart[1], apart[0], then]
    }
}

/// A convolution's weights as the engine reads them: what is added to each channel, then for each `WIDE` channels it gives, for
/// each place and each channel there, the `WIDE` weights
fn packed(weights: &Const, plus: &[f32]) -> Vec<f32> {
    let (from, &[out, each, high, wide]) = (weights.floats(), &weights.shape[..]) else { return Vec::new() };
    let blocks = out.div_ceil(WIDE);
    let mut to = plus.to_vec();
    to.resize(blocks * WIDE, 0.0);
    for block in 0..blocks {
        for place in 0..high * wide {
            for c in 0..each {
                to.extend((block * WIDE..(block + 1) * WIDE).map(|o| if o < out { from[(o * each + c) * high * wide + place] } else { 0.0 }));
            }
        }
    }
    to
}

fn squeezed(shape: &[usize], axes: Option<&[i64]>) -> Result<Vec<usize>, String> {
    let gone = match axes {
        Some(a) => a.iter().map(|a| index(*a, shape.len())).collect::<Result<Vec<_>, _>>()?,
        None => (0..shape.len()).filter(|a| shape[*a] == 1).collect(),
    };
    if gone.iter().any(|a| shape[*a] != 1) {
        return Err("a dimension dropped that is more than one".into());
    }
    Ok((0..shape.len()).filter(|a| !gone.contains(a)).map(|a| shape[a]).collect())
}

fn unsqueezed(shape: &[usize], axes: &[i64]) -> Result<Vec<usize>, String> {
    let rank = shape.len() + axes.len();
    let new = axes.iter().map(|a| index(*a, rank)).collect::<Result<Vec<_>, _>>()?;
    let mut old = shape.iter();
    Ok((0..rank).map(|a| if new.contains(&a) { 1 } else { old.next().copied().unwrap_or(1) }).collect())
}
