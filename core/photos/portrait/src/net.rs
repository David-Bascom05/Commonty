//! A small reader and runner of the models Portrait finds people with: files
//! of the TFLite format (a FlatBuffer), plain float operations only, on the
//! processor. It knows just the operations those models have (`kind`) and
//! refuses any other. A file is foreign until its hash matched, and is read as
//! foreign even then: every place in it is checked, and nothing it says sizes
//! anything past `MOST`.
//! Written from the format's schema and the operations' documentation
//! (TensorFlow, Apache-2.0); no code of theirs is in it.

/// Most numbers one value of a model may hold, and all of them together.
const MOST: usize = 1 << 23;
const MOST_ALL: usize = 1 << 28;

type Res<T> = Result<T, String>;

fn bad<T>(what: &str) -> Res<T> { Err(format!("not a model that can be used: {what}")) }

/// The bytes, and a place of a table in them.
#[derive(Clone, Copy)]
struct Table<'a> { b: &'a [u8], at: usize }

fn u32_at(b: &[u8], at: usize) -> Res<u32> {
    match at.checked_add(4).and_then(|e| b.get(at..e)) { Some(s) => Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]])), None => bad("it is cut short") }
}
fn u16_at(b: &[u8], at: usize) -> Res<u16> {
    match at.checked_add(2).and_then(|e| b.get(at..e)) { Some(s) => Ok(u16::from_le_bytes([s[0], s[1]])), None => bad("it is cut short") }
}

impl<'a> Table<'a> {
    fn root(b: &'a [u8]) -> Res<Self> {
        if b.get(4..8) != Some(b"TFL3") { return bad("another kind of file"); }
        Ok(Table { b, at: u32_at(b, 0)? as usize })
    }
    // where field `n` lies, if it is there
    fn field(&self, n: usize) -> Res<Option<usize>> {
        let back = u32_at(self.b, self.at)? as i32;
        let Some(v) = (self.at as i64).checked_sub(i64::from(back)).and_then(|v| usize::try_from(v).ok()) else { return bad("a table outside it") };
        let slot = 4 + 2 * n;
        if slot + 2 > u16_at(self.b, v)? as usize { return Ok(None); }
        let off = u16_at(self.b, v + slot)? as usize;
        Ok((off != 0).then_some(self.at + off))
    }
    fn int(&self, n: usize, without: i32) -> Res<i32> {
        self.field(n)?.map_or(Ok(without), |p| Ok(u32_at(self.b, p)? as i32))
    }
    fn byte(&self, n: usize, without: u8) -> Res<u8> {
        self.field(n)?.map_or(Ok(without), |p| self.b.get(p).copied().ok_or_else(|| "not a model that can be used: it is cut short".into()))
    }
    fn float(&self, n: usize) -> Res<f32> { Ok(f32::from_bits(self.int(n, 0)? as u32)) }
    fn table(&self, n: usize) -> Res<Option<Table<'a>>> {
        let Some(p) = self.field(n)? else { return Ok(None) };
        Ok(Some(Table { b: self.b, at: p.saturating_add(u32_at(self.b, p)? as usize) }))
    }
    // a vector's bytes, `size` to an element
    fn vector(&self, n: usize, size: usize) -> Res<&'a [u8]> {
        let Some(t) = self.table(n)? else { return Ok(&[]) };
        let len = u32_at(self.b, t.at)? as usize;
        let from = t.at + 4;
        match len.checked_mul(size).and_then(|l| from.checked_add(l)).and_then(|e| self.b.get(from..e)) { Some(s) => Ok(s), None => bad("a list longer than it") }
    }
    fn ints(&self, n: usize) -> Res<Vec<i32>> {
        Ok(self.vector(n, 4)?.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    fn tables(&self, n: usize) -> Res<Vec<Table<'a>>> {
        let Some(t) = self.table(n)? else { return Ok(vec![]) };
        let len = self.vector(n, 4)?.len() / 4;
        (0..len).map(|i| { let p = t.at + 4 + 4 * i; Ok(Table { b: self.b, at: p.saturating_add(u32_at(self.b, p)? as usize) }) }).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act { None, Relu, Relu6 }

impl Act {
    fn of(b: u8) -> Res<Act> { match b { 0 => Ok(Act::None), 1 => Ok(Act::Relu), 3 => Ok(Act::Relu6), _ => bad("an activation it may not have") } }
    fn on(self, v: &mut [f32]) {
        match self {
            Act::None => {}
            Act::Relu => v.iter_mut().for_each(|x| *x = x.max(0.0)),
            Act::Relu6 => v.iter_mut().for_each(|x| *x = x.clamp(0.0, 6.0)),
        }
    }
}

/// How a window goes over a picture: its steps, its spread, and whether the
/// result keeps the picture's size (`same`).
#[derive(Clone, Copy, Debug)]
struct Steps { same: bool, sh: usize, sw: usize, dh: usize, dw: usize }

impl Steps {
    // one side's length after it, and what is added before
    fn side(same: bool, n: usize, k: usize, s: usize, d: usize) -> Res<(usize, usize)> {
        let k = (k - 1) * d + 1;
        if same {
            let out = n.div_ceil(s);
            return Ok((out, ((out - 1) * s + k).saturating_sub(n) / 2));
        }
        if n < k { return bad("a window larger than its picture"); }
        Ok(((n - k) / s + 1, 0))
    }
}

#[derive(Debug)]
enum Kind {
    // weights in columns of LANES outputs, for the sums in `conv`
    Conv { steps: Steps, k: [usize; 2], columns: Vec<[f32; LANES]>, bias: Vec<f32>, act: Act },
    Depth { steps: Steps, k: [usize; 2], act: Act },
    TransConv { sh: usize, sw: usize, bias: bool, weights: usize, input: usize },
    MaxPool { steps: Steps, k: [usize; 2], act: Act, places: bool },
    Unpool { k: [usize; 2] },
    Add(Act),
    Mul(Act),
    Plain(Act),
    Prelu,
    Logistic,
    Softmax(f32),
    Reshape,
    Pad,
    Concat(usize),
    Transpose(Vec<usize>),
    Sum(Vec<usize>),
    Bilinear { corners: bool, half: bool },
    Nearest { half: bool },
    DepthToSpace(usize),
}

#[derive(Debug)]
struct Step { kind: Kind, ins: Vec<usize>, outs: Vec<usize> }

/// A model read and checked, ready to run.
pub struct Net {
    shapes: Vec<Vec<usize>>,
    fixed: Vec<Option<Vec<f32>>>,
    whole: Vec<Option<Vec<i32>>>,
    steps: Vec<Step>,
    input: usize,
    outputs: Vec<usize>,
}

const LANES: usize = 16;

fn floats(b: &[u8]) -> Vec<f32> { b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() }

/// A half float as a whole one.
fn half(h: u16) -> f32 {
    let (s, e, m) = (u32::from(h >> 15) << 31, u32::from(h >> 10) & 31, u32::from(h & 1023));
    match e {
        0 => { let v = m as f32 / 16_777_216.0; if s != 0 { -v } else { v } }
        31 => f32::from_bits(s | 0x7f80_0000 | (m << 13)),
        _ => f32::from_bits(s | ((e + 112) << 23) | (m << 13)),
    }
}

fn count(shape: &[usize]) -> Res<usize> {
    match shape.iter().try_fold(1usize, |a, &b| a.checked_mul(b)) { Some(n) if n <= MOST => Ok(n), _ => bad("a value too large") }
}

// where the numbers of a thinned-out weight go: only its last side is thinned
fn filled(t: &Table, shape: &[usize], half_floats: &[u8]) -> Res<Vec<f32>> {
    let Some(s) = t.table(6)? else { return bad("a thinned weight without its places") };
    let order = s.ints(0)?;
    let dims = s.tables(2)?;
    if order.iter().enumerate().any(|(i, &o)| o as usize != i) || order.len() != shape.len() || dims.len() != shape.len() || s.field(1)?.is_some() && !s.ints(1)?.is_empty() { return bad("a weight thinned another way"); }
    let Some((last, before)) = dims.split_last() else { return bad("a weight without sides") };
    for d in before { if d.byte(0, 0)? != 0 { return bad("a weight thinned another way"); } }
    if last.byte(0, 0)? != 1 { return bad("a weight thinned another way"); }
    let list = |kind: usize, at: usize| -> Res<Vec<usize>> {
        let Some(v) = last.table(at)? else { return bad("a thinned weight without its places") };
        Ok(match last.byte(kind, 0)? {
            1 => v.ints(0)?.into_iter().map(|x| x as usize).collect(),
            2 => v.vector(0, 2)?.chunks_exact(2).map(|c| usize::from(u16::from_le_bytes([c[0], c[1]]))).collect(),
            3 => v.vector(0, 1)?.iter().map(|&x| usize::from(x)).collect(),
            _ => return bad("a weight thinned another way"),
        })
    };
    let (ends, places) = (list(2, 3)?, list(4, 5)?);
    let wide = *shape.last().unwrap_or(&1);
    let n = count(shape)?;
    if wide == 0 || ends.len() != n / wide + 1 || half_floats.len() != places.len() * 2 || ends.last() != Some(&places.len()) { return bad("a thinned weight that does not add up"); }
    let mut out = vec![0.0; n];
    for (row, w) in ends.windows(2).enumerate() {
        if w[0] > w[1] || w[1] > places.len() { return bad("a thinned weight that does not add up"); }
        for i in w[0]..w[1] {
            if places[i] >= wide { return bad("a thinned weight that does not add up"); }
            out[row * wide + places[i]] = half(u16::from_le_bytes([half_floats[2 * i], half_floats[2 * i + 1]]));
        }
    }
    Ok(out)
}

impl Net {
    /// A model from its file's bytes.
    pub fn read(b: &[u8]) -> Res<Net> {
        let model = Table::root(b)?;
        let codes = model.tables(1)?;
        let graphs = model.tables(2)?;
        let buffers = model.tables(4)?;
        let [graph] = graphs[..] else { return bad("more than one part") };
        let tensors = graph.tables(0)?;
        let mut shapes = Vec::new();
        let mut fixed: Vec<Option<Vec<f32>>> = Vec::new();
        let mut whole = Vec::new();
        let mut all = 0;
        for t in &tensors {
            let shape: Vec<usize> = t.ints(0)?.into_iter().map(|d| usize::try_from(d).unwrap_or(usize::MAX)).collect();
            let n = count(&shape)?;
            if shape.len() > 4 || n == 0 { return bad("a value of a shape it may not have"); }
            all += n;
            if all > MOST_ALL { return bad("too many values"); }
            let kind = t.byte(1, 0)?;
            let data = match buffers.get(t.int(2, 0)? as usize) { Some(b) => b.vector(0, 1)?, None => return bad("a value from nowhere") };
            let thin = t.field(6)?.is_some();
            let (mut f, mut i) = (None, None);
            if !data.is_empty() {
                match kind {
                    1 if thin => f = Some(filled(t, &shape, data)?),
                    0 if data.len() == n * 4 => f = Some(floats(data)),
                    1 if data.len() == n * 2 => f = Some(data.chunks_exact(2).map(|c| half(u16::from_le_bytes([c[0], c[1]]))).collect()),
                    2 if data.len() == n * 4 => i = Some(data.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()),
                    _ => return bad("a value of a kind it may not have"),
                }
                if f.iter().flatten().any(|v: &f32| !v.is_finite()) { return bad("a weight that is no number"); }
            }
            shapes.push(shape);
            fixed.push(f);
            whole.push(i);
        }
        let place = |i: i32| match usize::try_from(i) { Ok(i) if i < tensors.len() => Ok(i), _ => bad("a step on nothing") };
        let [input] = graph.ints(1)?[..] else { return bad("more than one input") };
        let input = place(input)?;
        let outputs = graph.ints(2)?.into_iter().map(place).collect::<Res<Vec<_>>>()?;
        let mut net = Net { shapes, fixed, whole, steps: vec![], input, outputs };
        // what is there when a step runs: what is fixed, the input, and what steps before it made
        let mut there: Vec<bool> = net.fixed.iter().map(Option::is_some).collect();
        there[input] = true;
        for op in graph.tables(3)? {
            let code = match codes.get(op.int(0, 0)? as usize) { Some(c) => c, None => return bad("a step without a name") };
            let n = code.int(3, 0)?.max(i32::from(code.byte(0, 0)?));
            let own = if n == 32 { code.vector(1, 1)? } else { b"" };
            // an optional input left out is -1
            let ins = op.ints(1)?.into_iter().filter(|&i| i != -1).map(place).collect::<Res<Vec<_>>>()?;
            let outs = op.ints(2)?.into_iter().map(place).collect::<Res<Vec<_>>>()?;
            if ins.is_empty() || outs.is_empty() || outs.iter().any(|&o| there[o]) { return bad("a step on nothing"); }
            for &i in &ins { if !there[i] && net.whole[i].is_none() { return bad("a step before what it needs"); } }
            // what was made smaller for the file is already whole here
            if n == 6 || n == 124 {
                if ins.len() != 1 || outs.len() != 1 || net.shapes[ins[0]] != net.shapes[outs[0]] || net.fixed[ins[0]].is_none() { return bad("a weight that does not add up"); }
                there[outs[0]] = true;
                net.fixed[outs[0]] = net.fixed[ins[0]].take();
                continue;
            }
            let opt = op.table(4)?;
            let step = net.step(n, own, opt, op.vector(5, 1)?, ins, outs)?;
            for &o in &step.outs { there[o] = true; }
            net.steps.push(step);
        }
        if net.outputs.is_empty() || net.outputs.iter().any(|&o| !there[o]) { return bad("an output nothing makes"); }
        Ok(net)
    }

    // a step with its numbers, its sizes held to what the file says they are
    fn step(&mut self, n: i32, own: &[u8], opt: Option<Table>, raw: &[u8], ins: Vec<usize>, outs: Vec<usize>) -> Res<Step> {
        let int = |f: usize, d: i32| opt.map_or(Ok(d), |o| o.int(f, d));
        let byte = |f: usize, d: u8| opt.map_or(Ok(d), |o| o.byte(f, d));
        let size = |v: i32| match usize::try_from(v) { Ok(v) if (1..=4096).contains(&v) => Ok(v), _ => bad("a step of a size it may not have") };
        let shape = |i: usize| -> Res<&Vec<usize>> { ins.get(i).map(|&t| &self.shapes[t]).ok_or_else(|| "not a model that can be used: a step lacks something".to_string()) };
        let four = |i: usize| -> Res<[usize; 4]> { <[usize; 4]>::try_from(&shape(i)?[..]).or_else(|_| bad("a picture without four sides")) };
        let list = |i: usize| -> Res<&Vec<i32>> { ins.get(i).and_then(|&t| self.whole[t].as_ref()).ok_or_else(|| "not a model that can be used: a step lacks something".to_string()) };
        let said = &self.shapes[outs[0]];
        let same_as = |want: &[usize]| if said == want { Ok(()) } else { bad("sizes that do not add up") };
        let several = |want: usize| if ins.len() == want { Ok(()) } else { bad("a step lacks something") };
        let act = |f: usize| Act::of(byte(f, 0)?);
        let kind = match (n, own) {
            (3 | 4, _) => {
                let ([b, h, w, c], [o, kh, kw, i]) = (four(0)?, four(1)?);
                let depth = n == 4;
                let (da, aa) = if depth { (5, 4) } else { (4, 3) };
                let steps = Steps { same: byte(0, 0)? == 0, sw: size(int(1, 1)?)?, sh: size(int(2, 1)?)?, dw: size(int(da, 1)?)?, dh: size(int(da + 1, 1)?)? };
                let (oh, _) = Steps::side(steps.same, h, kh, steps.sh, steps.dh)?;
                let (ow, _) = Steps::side(steps.same, w, kw, steps.sw, steps.dw)?;
                let (weights, bias) = (ins[1], ins.get(2).copied());
                let outc = if depth { c } else { o };
                if b != 1 || i != c || depth && o != 1 || ins.len() > 3 || bias.is_some_and(|b| self.shapes[b] != [outc]) { return bad("weights that do not add up"); }
                same_as(&[1, oh, ow, outc])?;
                let Some(f) = self.fixed[weights].as_ref() else { return bad("weights that are not fixed") };
                if bias.is_some_and(|b| self.fixed[b].is_none()) { return bad("weights that are not fixed"); }
                if depth { Kind::Depth { steps, k: [kh, kw], act: act(aa)? } } else {
                    let each = kh * kw * i;
                    let mut columns = vec![[0.0; LANES]; o.div_ceil(LANES) * each];
                    for (x, row) in f.chunks_exact(each).enumerate() {
                        for (to, v) in columns[x / LANES * each..].iter_mut().zip(row) { to[x % LANES] = *v; }
                    }
                    let mut bias = bias.and_then(|b| self.fixed[b].clone()).unwrap_or_default();
                    bias.resize(o.div_ceil(LANES) * LANES, 0.0);
                    Kind::Conv { steps, k: [kh, kw], columns, bias, act: act(aa)? }
                }
            }
            (67, _) | (32, b"Convolution2DTransposeBias") => {
                let (input, weights, at) = if n == 67 { (2, 1, 1) } else { (0, 1, 0) };
                let (sw, sh) = if n == 67 { (size(int(1, 1)?)?, size(int(2, 1)?)?) } else { let p = Self::raw(raw, 3)?; (size(p[1])?, size(p[2])?) };
                let ([b, h, w, c], [o, kh, kw, i]) = (four(input)?, four(weights)?);
                let bias = ins.len() > 2 + at;
                // the size it makes is the file's to say, as far as its steps allow
                let fits = |n: usize, out: usize, s: usize, k: usize| out.div_ceil(s) == n || out == (n - 1) * s + k;
                let [1, oh, ow, oc] = said[..] else { return bad("sizes that do not add up") };
                if b != 1 || i != c || o != oc || !fits(h, oh, sh, kh) || !fits(w, ow, sw, kw) || self.fixed[ins[weights]].is_none() || ins.len() > 3 + at || bias && shape(2 + at)?[..] != [o] { return bad("weights that do not add up"); }
                Kind::TransConv { sh, sw, bias, weights, input }
            }
            (17, _) | (32, b"MaxPoolingWithArgmax2D") => {
                let [b, h, w, c] = four(0)?;
                let places = n == 32;
                let (steps, k, a) = if places {
                    let p = Self::raw(raw, 5)?;
                    (Steps { same: p[0] == 1, sw: size(p[1])?, sh: size(p[2])?, dh: 1, dw: 1 }, [size(p[4])?, size(p[3])?], Act::None)
                } else {
                    (Steps { same: byte(0, 0)? == 0, sw: size(int(1, 1)?)?, sh: size(int(2, 1)?)?, dh: 1, dw: 1 }, [size(int(4, 1)?)?, size(int(3, 1)?)?], act(5)?)
                };
                let (oh, _) = Steps::side(steps.same, h, k[0], steps.sh, 1)?;
                let (ow, _) = Steps::side(steps.same, w, k[1], steps.sw, 1)?;
                if b != 1 { return bad("more than one picture"); }
                same_as(&[1, oh, ow, c])?;
                if places && (outs.len() != 2 || self.shapes[outs[1]] != *said) { return bad("sizes that do not add up"); }
                Kind::MaxPool { steps, k, act: a, places }
            }
            (32, b"MaxUnpooling2D") => {
                let [b, h, w, c] = four(0)?;
                let p = Self::raw(raw, 5)?;
                let k = [size(p[4])?, size(p[3])?];
                if b != 1 || four(1)? != [b, h, w, c] || [p[2], p[1]] != [p[4], p[3]] { return bad("sizes that do not add up"); }
                same_as(&[1, h * k[0], w * k[1], c])?;
                Kind::Unpool { k }
            }
            (0 | 18, _) => {
                several(2)?;
                let (a, b) = (shape(0)?, shape(1)?);
                let long = a.len().max(b.len());
                let side = |s: &[usize], i: usize| if i + s.len() < long { 1 } else { s[i + s.len() - long] };
                let mut want = vec![0; long];
                for (i, v) in want.iter_mut().enumerate() {
                    let (x, y) = (side(a, i), side(b, i));
                    if x != y && x != 1 && y != 1 { return bad("sizes that do not add up"); }
                    *v = x.max(y);
                }
                same_as(&want)?;
                if n == 0 { Kind::Add(act(0)?) } else { Kind::Mul(act(0)?) }
            }
            (14 | 19 | 21 | 25, _) => {
                several(1)?;
                same_as(shape(0)?)?;
                match n { 14 => Kind::Logistic, 19 => Kind::Plain(Act::Relu), 21 => Kind::Plain(Act::Relu6), _ => Kind::Softmax(match opt { Some(o) => o.float(0)?, None => 1.0 }) }
            }
            (54, _) => {
                several(2)?;
                same_as(shape(0)?)?;
                let c = *shape(0)?.last().unwrap_or(&0);
                if count(shape(1)?)? != c || shape(1)?.last() != Some(&c) { return bad("sizes that do not add up"); }
                Kind::Prelu
            }
            (22, _) => {
                if count(shape(0)?)? != count(said)? { return bad("sizes that do not add up"); }
                Kind::Reshape
            }
            (34, _) => {
                several(2)?;
                let (from, by) = (shape(0)?, list(1)?);
                if by.len() != from.len() * 2 { return bad("sizes that do not add up"); }
                let want = from.iter().zip(by.chunks_exact(2)).map(|(n, p)| Ok(n + usize::try_from(p[0]).or(bad("sizes that do not add up"))? + usize::try_from(p[1]).or(bad("sizes that do not add up"))?)).collect::<Res<Vec<_>>>()?;
                same_as(&want)?;
                Kind::Pad
            }
            (2, _) => {
                let first = shape(0)?.clone();
                let axis = int(0, 0)?;
                let axis = if axis < 0 { axis + first.len() as i32 } else { axis } as usize;
                if axis >= first.len() || byte(1, 0)? != 0 { return bad("a step of a size it may not have"); }
                let mut want = first.clone();
                want[axis] = 0;
                for &i in &ins {
                    let s = &self.shapes[i];
                    if s.len() != first.len() || s.iter().zip(&first).enumerate().any(|(d, (x, y))| d != axis && x != y) { return bad("sizes that do not add up"); }
                    want[axis] += s[axis];
                }
                same_as(&want)?;
                Kind::Concat(axis)
            }
            (39, _) => {
                several(2)?;
                let from = shape(0)?;
                let to: Vec<usize> = list(1)?.iter().map(|&p| p as usize).collect();
                let mut seen = to.clone();
                seen.sort_unstable();
                if seen != (0..from.len()).collect::<Vec<_>>() { return bad("sides that do not add up"); }
                same_as(&to.iter().map(|&p| from[p]).collect::<Vec<_>>())?;
                Kind::Transpose(to)
            }
            (74, _) => {
                several(2)?;
                let from = shape(0)?;
                let over: Vec<usize> = list(1)?.iter().map(|&a| if a < 0 { a + from.len() as i32 } else { a } as usize).collect();
                let want: Vec<usize> = from.iter().enumerate().map(|(i, &n)| if over.contains(&i) { 1 } else { n }).collect();
                if over.iter().any(|&a| a >= from.len()) || count(said)? != count(&want)? { return bad("sizes that do not add up"); }
                Kind::Sum(over)
            }
            (23 | 97, _) => {
                let [b, _, _, c] = four(0)?;
                let [sb, _, _, sc] = said[..] else { return bad("sizes that do not add up") };
                if b != 1 || sb != 1 || sc != c { return bad("sizes that do not add up"); }
                if n == 23 { Kind::Bilinear { corners: byte(2, 0)? != 0, half: byte(3, 0)? != 0 } } else if byte(0, 0)? != 0 { return bad("a resize it may not have") } else { Kind::Nearest { half: byte(1, 0)? != 0 } }
            }
            (5, _) => {
                let ([b, h, w, c], s) = (four(0)?, size(int(0, 1)?)?);
                if b != 1 || c % (s * s) != 0 { return bad("sizes that do not add up"); }
                same_as(&[1, h * s, w * s, c / (s * s)])?;
                Kind::DepthToSpace(s)
            }
            _ => return Err(format!("not a model that can be used: step {n} {}", String::from_utf8_lossy(own))),
        };
        Ok(Step { kind, ins, outs })
    }

    fn raw(b: &[u8], n: usize) -> Res<Vec<i32>> {
        if b.len() < n * 4 { return bad("a step lacks something"); }
        Ok(b.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }

    /// The input's sides: one picture, its height, its width, its channels.
    pub fn input(&self) -> &[usize] { &self.shapes[self.input] }
    /// Each output's sides, in their order.
    pub fn outputs(&self) -> Vec<&[usize]> { self.outputs.iter().map(|&o| &self.shapes[o][..]).collect() }

    /// What the model makes of `input`, its outputs in their order.
    pub fn run(&self, input: &[f32]) -> Res<Vec<Vec<f32>>> {
        if input.len() != count(&self.shapes[self.input])? { return Err("a picture of another size than the model's".into()); }
        let mut made: Vec<Option<Vec<f32>>> = vec![None; self.shapes.len()];
        made[self.input] = Some(input.to_vec());
        // after which step each is needed no more
        let mut last = vec![0; self.shapes.len()];
        for (n, s) in self.steps.iter().enumerate() { for &i in &s.ins { last[i] = n; } }
        for (n, s) in self.steps.iter().enumerate() {
            let outs = self.make(s, &made)?;
            for (&o, v) in s.outs.iter().zip(outs) { made[o] = Some(v); }
            for &i in &s.ins { if last[i] == n && !self.outputs.contains(&i) { made[i] = None; } }
        }
        self.outputs.iter().map(|&o| made[o].clone().or_else(|| self.fixed[o].clone()).ok_or_else(|| "a model that made nothing".to_string())).collect()
    }

    fn make(&self, s: &Step, made: &[Option<Vec<f32>>]) -> Res<Vec<Vec<f32>>> {
        let get = |i: usize| -> Res<&[f32]> { let t = s.ins[i]; made[t].as_deref().or(self.fixed[t].as_deref()).ok_or_else(|| "a model's step without its input".to_string()) };
        let sides = |i: usize| &self.shapes[s.ins[i]][..];
        let to = &self.shapes[s.outs[0]][..];
        let n = count(to)?;
        let x = get(match s.kind { Kind::TransConv { input, .. } => input, _ => 0 })?;
        let mut out = vec![0.0f32; n];
        match &s.kind {
            Kind::Conv { steps, k, columns, bias, act } => conv(x, sides(0), &mut out, to, steps, *k, columns, bias, *act),
            Kind::Depth { steps, k, act } => depth(x, sides(0), &mut out, to, steps, *k, get(1)?, if s.ins.len() > 2 { get(2)? } else { &[] }, *act),
            Kind::TransConv { sh, sw, bias, weights, input } => {
                let (f, a, k) = (get(*weights)?, sides(*input), sides(*weights));
                let (h, w, c, oc) = (a[1], a[2], a[3], to[3]);
                let before = |n: usize, s: usize, k: usize, o: usize| ((n - 1) * s + k).saturating_sub(o) / 2;
                let (top, left) = (before(h, *sh, k[1], to[1]), before(w, *sw, k[2], to[2]));
                for y in 0..h { for xx in 0..w {
                    let px = &x[(y * w + xx) * c..][..c];
                    for ky in 0..k[1] { for kx in 0..k[2] {
                        let (oy, ox) = ((y * sh + ky).wrapping_sub(top), (xx * sw + kx).wrapping_sub(left));
                        if oy >= to[1] || ox >= to[2] { continue; }
                        let o = &mut out[(oy * to[2] + ox) * oc..][..oc];
                        for (n, v) in o.iter_mut().enumerate() {
                            let row = &f[((n * k[1] + ky) * k[2] + kx) * c..][..c];
                            *v += px.iter().zip(row).map(|(a, b)| a * b).sum::<f32>();
                        }
                    } }
                } }
                if *bias { let b = get(s.ins.len() - 1)?; for o in out.chunks_exact_mut(oc) { o.iter_mut().zip(b).for_each(|(o, b)| *o += b); } }
            }
            Kind::MaxPool { steps, k, act, places } => {
                let a = sides(0);
                let (h, w, c) = (a[1], a[2], a[3]);
                let (top, left) = (Steps::side(steps.same, h, k[0], steps.sh, 1)?.1, Steps::side(steps.same, w, k[1], steps.sw, 1)?.1);
                let mut at = vec![0.0f32; if *places { n } else { 0 }];
                out.fill(f32::NEG_INFINITY);
                for oy in 0..to[1] { for ox in 0..to[2] { for ky in 0..k[0] { for kx in 0..k[1] {
                    let (y, xx) = ((oy * steps.sh + ky).wrapping_sub(top), (ox * steps.sw + kx).wrapping_sub(left));
                    if y >= h || xx >= w { continue; }
                    let base = (oy * to[2] + ox) * c;
                    for ch in 0..c {
                        let v = x[(y * w + xx) * c + ch];
                        if v > out[base + ch] { out[base + ch] = v; if *places { at[base + ch] = (ky * k[1] + kx) as f32; } }
                    }
                } } } }
                act.on(&mut out);
                if *places { return Ok(vec![out, at]); }
            }
            Kind::Unpool { k } => {
                let (at, a) = (get(1)?, sides(0));
                let (w, c) = (a[2], a[3]);
                for (i, (v, p)) in x.iter().zip(at).enumerate() {
                    let (ch, xx, y, p) = (i % c, i / c % w, i / c / w, (*p as usize).min(k[0] * k[1] - 1));
                    out[((y * k[0] + p / k[1]) * to[2] + xx * k[1] + p % k[1]) * c + ch] = *v;
                }
            }
            Kind::Add(a) => { both(x, sides(0), get(1)?, sides(1), &mut out, to, |a, b| a + b); a.on(&mut out); }
            Kind::Mul(a) => { both(x, sides(0), get(1)?, sides(1), &mut out, to, |a, b| a * b); a.on(&mut out); }
            Kind::Plain(a) => { out.copy_from_slice(x); a.on(&mut out); }
            Kind::Prelu => { let p = get(1)?; for (o, x) in out.chunks_exact_mut(p.len()).zip(x.chunks_exact(p.len())) { for ((o, &x), &a) in o.iter_mut().zip(x).zip(p) { *o = if x < 0.0 { x * a } else { x }; } } }
            Kind::Logistic => out.iter_mut().zip(x).for_each(|(o, x)| *o = 1.0 / (1.0 + (-x).exp())),
            Kind::Softmax(b) => {
                let c = to[to.len() - 1];
                for (o, x) in out.chunks_exact_mut(c).zip(x.chunks_exact(c)) {
                    let top = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    o.iter_mut().zip(x).for_each(|(o, x)| *o = ((x - top) * b).exp());
                    let sum: f32 = o.iter().sum();
                    o.iter_mut().for_each(|o| *o /= sum);
                }
            }
            Kind::Reshape => out.copy_from_slice(x),
            Kind::Pad => {
                let (from, by) = (sides(0), self.whole[s.ins[1]].as_deref().unwrap_or_default());
                let (strides, before) = (strides(to), by.iter().step_by(2).map(|&p| p as usize).collect::<Vec<_>>());
                each(from, |i, at| out[at.iter().zip(&before).zip(&strides).map(|((a, b), s)| (a + b) * s).sum::<usize>()] = x[i]);
            }
            Kind::Concat(axis) => {
                let inner: usize = to[axis + 1..].iter().product();
                let wide = to[*axis] * inner;
                let mut from = 0;
                for i in 0..s.ins.len() {
                    let w = sides(i)[*axis] * inner;
                    for (o, x) in out.chunks_exact_mut(wide).zip(get(i)?.chunks_exact(w)) { o[from..from + w].copy_from_slice(x); }
                    from += w;
                }
            }
            Kind::Transpose(p) => { let st = strides(sides(0)); each(to, |i, at| out[i] = x[at.iter().zip(p).map(|(a, &p)| a * st[p]).sum::<usize>()]); }
            Kind::Sum(over) => {
                let kept: Vec<usize> = sides(0).iter().enumerate().map(|(i, &n)| if over.contains(&i) { 1 } else { n }).collect();
                let st = strides(&kept);
                each(sides(0), |i, at| out[at.iter().zip(&st).enumerate().map(|(d, (a, s))| if over.contains(&d) { 0 } else { a * s }).sum::<usize>()] += x[i]);
            }
            Kind::Bilinear { corners, half } => {
                let a = sides(0);
                let (h, w, c) = (a[1], a[2], a[3]);
                let line = |from: usize, to: usize| -> Vec<(usize, usize, f32)> {
                    let scale = if *corners && to > 1 { (from - 1) as f32 / (to - 1) as f32 } else { from as f32 / to as f32 };
                    (0..to).map(|i| {
                        let p = if *half { ((i as f32 + 0.5) * scale - 0.5).max(0.0) } else { i as f32 * scale };
                        let a = (p.floor() as usize).min(from - 1);
                        (a, (a + 1).min(from - 1), p - a as f32)
                    }).collect()
                };
                let (ys, xs) = (line(h, to[1]), line(w, to[2]));
                for (row, &(y0, y1, fy)) in out.chunks_exact_mut(to[2] * c).zip(&ys) { for (o, &(x0, x1, fx)) in row.chunks_exact_mut(c).zip(&xs) {
                    let p = |y: usize, xx: usize| &x[(y * w + xx) * c..][..c];
                    let (a, b, d, e) = (p(y0, x0), p(y0, x1), p(y1, x0), p(y1, x1));
                    for i in 0..c { o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (d[i] * (1.0 - fx) + e[i] * fx) * fy; }
                } }
            }
            Kind::Nearest { half } => {
                let a = sides(0);
                let (h, w, c) = (a[1], a[2], a[3]);
                let at = |i: usize, from: usize, to: usize| (((i as f32 + if *half { 0.5 } else { 0.0 }) * from as f32 / to as f32).floor() as usize).min(from - 1);
                for y in 0..to[1] { for xx in 0..to[2] { out[(y * to[2] + xx) * c..][..c].copy_from_slice(&x[(at(y, h, to[1]) * w + at(xx, w, to[2])) * c..][..c]); } }
            }
            Kind::DepthToSpace(b) => {
                let (w, c) = (sides(0)[2], sides(0)[3]);
                for (i, o) in out.chunks_exact_mut(to[3]).enumerate() {
                    let (y, xx) = (i / to[2], i % to[2]);
                    o.copy_from_slice(&x[(y / b * w + xx / b) * c + (y % b * b + xx % b) * to[3]..][..to[3]]);
                }
            }
        }
        Ok(vec![out])
    }
}

fn strides(shape: &[usize]) -> Vec<usize> {
    let mut s = vec![1; shape.len()];
    for i in (0..shape.len().saturating_sub(1)).rev() { s[i] = s[i + 1] * shape[i + 1]; }
    s
}

// every place of a shape in its order
fn each(shape: &[usize], mut f: impl FnMut(usize, &[usize])) {
    let mut at = vec![0; shape.len()];
    for i in 0..shape.iter().product() {
        f(i, &at);
        for d in (0..shape.len()).rev() { at[d] += 1; if at[d] < shape[d] { break; } at[d] = 0; }
    }
}

// two values, one of them perhaps the same along a side
fn both(a: &[f32], sa: &[usize], b: &[f32], sb: &[usize], out: &mut [f32], to: &[usize], f: impl Fn(f32, f32) -> f32) {
    if sa == sb { for ((o, a), b) in out.iter_mut().zip(a).zip(b) { *o = f(*a, *b); } return; }
    let along = |s: &[usize]| { let st = strides(s); let skip = to.len() - s.len(); (0..to.len()).map(|i| if i < skip || s[i - skip] == 1 { 0 } else { st[i - skip] }).collect::<Vec<_>>() };
    let (ka, kb) = (along(sa), along(sb));
    each(to, |i, at| { let p = |k: &[usize]| at.iter().zip(k).map(|(a, k)| a * k).sum::<usize>(); out[i] = f(a[p(&ka)], b[p(&kb)]); });
}

/// Rows of `out`, each `wide` long, made by `f` from its number on a few
/// threads when there is enough to do.
pub(crate) fn rows<T: Send>(out: &mut [T], wide: usize, work: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    // a thread costs about as much to start as a million sums
    let many = std::thread::available_parallelism().map_or(1, usize::from).min(8).min(work / 3_000_000 + 1);
    let high = out.len() / wide.max(1);
    if many < 2 || high < 2 { out.chunks_exact_mut(wide.max(1)).enumerate().for_each(|(y, r)| f(y, r)); return; }
    let part = high.div_ceil(many);
    std::thread::scope(|s| { for (n, rows) in out.chunks_mut(part * wide).enumerate() { let f = &f; s.spawn(move || rows.chunks_exact_mut(wide).enumerate().for_each(|(y, r)| f(n * part + y, r))); } });
}

// what one pixel's window gives LANES outputs
#[inline(always)]
fn sums(seen: &[f32], col: &[[f32; LANES]], bias: &[f32]) -> [f32; LANES] {
    let mut s = [0.0f32; LANES];
    for (v, f) in seen.iter().zip(col) { for i in 0..LANES { s[i] += v * f[i]; } }
    for (s, b) in s.iter_mut().zip(bias) { *s += b; }
    s
}

#[allow(clippy::too_many_arguments)]
fn conv(x: &[f32], from: &[usize], out: &mut [f32], to: &[usize], st: &Steps, k: [usize; 2], columns: &[[f32; LANES]], bias: &[f32], act: Act) {
    let (h, w, c, oc) = (from[1], from[2], from[3], to[3]);
    let before = |n, k, s, d| Steps::side(st.same, n, k, s, d).map_or(0, |v| v.1);
    let (top, left) = (before(h, k[0], st.sh, st.dh), before(w, k[1], st.sw, st.dw));
    let each = k[0] * k[1] * c;
    rows(out, to[2] * oc, to[1] * to[2] * oc * each, |oy, row| {
        let mut window = vec![0.0; each];
        for (ox, o) in row.chunks_exact_mut(oc).enumerate() {
            let seen: &[f32] = if k == [1, 1] { &x[(oy * st.sh * w + ox * st.sw) * c..][..c] } else {
                for ky in 0..k[0] { for kx in 0..k[1] {
                    let (y, xx) = ((oy * st.sh + ky * st.dh).wrapping_sub(top), (ox * st.sw + kx * st.dw).wrapping_sub(left));
                    let to = &mut window[(ky * k[1] + kx) * c..][..c];
                    if y < h && xx < w { to.copy_from_slice(&x[(y * w + xx) * c..][..c]); } else { to.fill(0.0); }
                } }
                &window
            };
            for ((o, col), bias) in o.chunks_mut(LANES).zip(columns.chunks_exact(each)).zip(bias.chunks_exact(LANES)) { o.copy_from_slice(&sums(seen, col, bias)[..o.len()]); }
        }
        act.on(row);
    });
}

#[allow(clippy::too_many_arguments)]
fn depth(x: &[f32], from: &[usize], out: &mut [f32], to: &[usize], st: &Steps, k: [usize; 2], f: &[f32], bias: &[f32], act: Act) {
    let (h, w, c) = (from[1], from[2], from[3]);
    let before = |n, k, s, d| Steps::side(st.same, n, k, s, d).map_or(0, |v| v.1);
    let (top, left) = (before(h, k[0], st.sh, st.dh), before(w, k[1], st.sw, st.dw));
    rows(out, to[2] * c, to[1] * to[2] * c * k[0] * k[1], |oy, row| {
        for (ox, o) in row.chunks_exact_mut(c).enumerate() {
            if !bias.is_empty() { o.copy_from_slice(bias); }
            for ky in 0..k[0] { for kx in 0..k[1] {
                let (y, xx) = ((oy * st.sh + ky * st.dh).wrapping_sub(top), (ox * st.sw + kx * st.dw).wrapping_sub(left));
                if y >= h || xx >= w { continue; }
                let (x, f) = (&x[(y * w + xx) * c..][..c], &f[(ky * k[1] + kx) * c..][..c]);
                for ((o, x), f) in o.iter_mut().zip(x).zip(f) { *o += x * f; }
            } }
        }
        act.on(row);
    });
}
