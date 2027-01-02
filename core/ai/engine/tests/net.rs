//! A network read from an ONNX file (docs/design/photos.md, People): small
//! ones written here byte by byte, whose answers can be worked out by hand,
//! and files made to do harm.
use commonty_ai_engine::net::Net;
use commonty_ai_engine::onnx;
use std::sync::Arc;
mod common;

fn open(f: &[u8], shape: [usize; 4], threads: u32) -> Result<Net, String> {
    Net::open(onnx::read(f)?, shape, threads, Arc::default())
}

fn varint(mut v: u64) -> Vec<u8> {
    let mut b = Vec::new();
    while v > 0x7f {
        b.push(v as u8 | 0x80);
        v >>= 7;
    }
    b.push(v as u8);
    b
}
fn number(field: u64, v: i64) -> Vec<u8> {
    [varint(field << 3), varint(v as u64)].concat()
}
fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
    [varint(field << 3 | 2), varint(b.len() as u64), b.to_vec()].concat()
}
fn given(name: &str, shape: &[i64], v: &[f32]) -> Vec<u8> {
    let raw: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
    tensor(name, shape, 1, &raw)
}
fn whole(name: &str, v: &[i64]) -> Vec<u8> {
    tensor(name, &[v.len() as i64], 7, &v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>())
}
fn tensor(name: &str, shape: &[i64], kind: i64, raw: &[u8]) -> Vec<u8> {
    bytes(5, &[shape.iter().flat_map(|d| number(1, *d)).collect(), number(2, kind), bytes(8, name.as_bytes()), bytes(9, raw)].concat())
}
fn wholes(name: &str, v: &[i64]) -> Vec<u8> {
    bytes(5, &[bytes(1, name.as_bytes()), v.iter().flat_map(|i| number(8, *i)).collect(), number(20, 7)].concat())
}
fn one(name: &str, v: i64) -> Vec<u8> {
    bytes(5, &[bytes(1, name.as_bytes()), number(3, v), number(20, 2)].concat())
}
fn step(op: &str, from: &[&str], to: &str, said: &[Vec<u8>]) -> Vec<u8> {
    bytes(1, &[from.iter().flat_map(|f| bytes(1, f.as_bytes())).collect(), bytes(2, to.as_bytes()), bytes(4, op.as_bytes()), said.concat()].concat())
}
fn value(field: u64, name: &str, shape: &[i64]) -> Vec<u8> {
    let dims: Vec<u8> = shape.iter().flat_map(|d| bytes(1, &number(1, *d))).collect();
    bytes(field, &[bytes(1, name.as_bytes()), bytes(2, &bytes(1, &[number(1, 1), bytes(2, &dims)].concat()))].concat())
}
/// A file with these parts, from "x" of this shape to "y"
fn file(shape: &[i64], parts: &[Vec<u8>]) -> Vec<u8> {
    bytes(7, &[parts.concat(), value(11, "x", shape), value(12, "y", &[])].concat())
}
fn run(shape: [usize; 4], f: &[u8], x: &[f32]) -> (Vec<usize>, Vec<f32>) {
    let mut out = open(f, shape, 2).unwrap().run(x).unwrap().expect("nobody stopped it");
    let (name, shape, v) = out.remove(0);
    assert_eq!((name.as_str(), out.len()), ("y", 0));
    (shape, v)
}
fn refused(shape: [usize; 4], f: &[u8]) -> String {
    open(f, shape, 1).err().expect("refused")
}
fn near(a: &[f32], b: &[f32]) {
    assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-4 * b.abs().max(1.0)), "{a:?}\n{b:?}");
}

/// A convolution the slow and plain way
#[allow(clippy::too_many_arguments)]
fn plainly(x: &[f32], [c, h, w]: [usize; 3], k: &[f32], [o, each, kh, kw]: [usize; 4], stride: usize, pad: usize, apart: usize) -> Vec<f32> {
    let side = |n: usize, k: usize| (n + 2 * pad - apart * (k - 1) - 1) / stride + 1;
    let mut y = Vec::new();
    for o in 0..o {
        for j in 0..side(h, kh) {
            for i in 0..side(w, kw) {
                let mut s = 0.0;
                for e in 0..each {
                    let from = if each == 1 && c > 1 { o } else { e };
                    for a in 0..kh {
                        for b in 0..kw {
                            let (yy, xx) = ((j * stride + a * apart).wrapping_sub(pad), (i * stride + b * apart).wrapping_sub(pad));
                            if yy < h && xx < w {
                                s += x[(from * h + yy) * w + xx] * k[((o * each + e) * kh + a) * kw + b];
                            }
                        }
                    }
                }
                y.push(s);
            }
        }
    }
    y
}
fn some(n: usize) -> Vec<f32> {
    (0..n).map(|i| ((i * 7919 + 13) % 101) as f32 / 50.0 - 1.0).collect()
}

#[test]
fn a_kernel_goes_over_a_picture_as_it_should_at_every_size() {
    // (kernels, channels, kernel's height and width, stride, padding, apart, each channel by itself)
    for (o, c, kh, kw, stride, pad, apart, alone) in [
        (5, 3, 3, 3, 1, 1, 1, false), (8, 40, 3, 3, 2, 1, 1, false), (1, 1, 1, 1, 1, 0, 1, false), (7, 6, 1, 1, 2, 0, 1, false),
        (3, 2, 2, 2, 2, 0, 1, false), (4, 3, 3, 3, 1, 2, 2, false), (6, 6, 3, 3, 1, 1, 1, true), (6, 6, 3, 3, 2, 1, 1, true), (5, 5, 5, 3, 1, 2, 1, true),
    ] {
        for (h, w) in [(7, 9), (16, 16), (11, 33)] {
            let each = if alone { 1 } else { c };
            let (x, k) = (some(c * h * w), some(o * each * kh * kw));
            let said = [wholes("strides", &[stride as i64; 2]), wholes("pads", &[pad as i64; 4]), wholes("dilations", &[apart as i64; 2]), one("group", if alone { c as i64 } else { 1 })];
            let f = file(&[1, c as i64, h as i64, w as i64], &[given("k", &[o as i64, each as i64, kh as i64, kw as i64], &k), step("Conv", &["x", "k"], "y", &said)]);
            let (_, y) = run([1, c, h, w], &f, &x);
            near(&y, &plainly(&x, [c, h, w], &k, [o, each, kh, kw], stride, pad, apart));
        }
    }
}

#[test]
fn a_scaling_after_a_kernel_is_the_same_put_into_it_or_not() {
    let norm = |from| step("BatchNormalization", &[from, "s", "b", "m", "v"], "n", &[]);
    let numbers = [given("k", &[2, 1, 1, 1], &[2.0, 3.0]), given("s", &[2], &[1.0, 2.0]), given("b", &[2], &[0.5, -1.0]), given("m", &[2], &[1.0, 2.0]), given("v", &[2], &[4.0, 1.0])].concat();
    let (x, conv) = ([1.0, 2.0], step("Conv", &["x", "k"], "c", &[]));
    // alone; and with the kernel's own answer asked for once more, when it must stay as it was
    let alone = file(&[1, 1, 1, 2], &[numbers.clone(), conv.clone(), norm("c"), step("Identity", &["n"], "y", &[])]);
    let more = file(&[1, 1, 1, 2], &[numbers.clone(), conv.clone(), norm("c"), step("Add", &["n", "c"], "y", &[])]);
    let named = file(&[1, 1, 1, 2], &[numbers, conv, step("Identity", &["c"], "d", &[]), norm("d"), step("Add", &["n", "c"], "y", &[])]);
    let c = [2.0, 4.0, 3.0, 6.0];
    let n = [(2.0 - 1.0) / 2.0 + 0.5, (4.0 - 1.0) / 2.0 + 0.5, (3.0 - 2.0) * 2.0 - 1.0, (6.0 - 2.0) * 2.0 - 1.0];
    near(&run([1, 1, 1, 2], &alone, &x).1, &n);
    let both: Vec<f32> = n.iter().zip(&c).map(|(a, b)| a + b).collect();
    near(&run([1, 1, 1, 2], &more, &x).1, &both);
    near(&run([1, 1, 1, 2], &named, &x).1, &both);
}

#[test]
fn the_other_steps_do_what_their_names_say() {
    let x = some(2 * 4 * 6);
    let f = |parts: &[Vec<u8>]| run([1, 2, 4, 6], &file(&[1, 2, 4, 6], parts), &x);
    let at = |c: usize, h: usize, w: usize| x[(c * 4 + h) * 6 + w];
    near(&f(&[given("s", &[2, 1, 1], &[0.1, 0.5]), step("PRelu", &["x", "s"], "y", &[])]).1, &x.iter().enumerate().map(|(i, v)| if *v < 0.0 { v * [0.1, 0.5][i / 24] } else { *v }).collect::<Vec<_>>());
    let (shape, y) = f(&[step("Transpose", &["x"], "y", &[wholes("perm", &[0, 2, 3, 1])])]);
    assert_eq!((shape, y[5 * 2 + 1], y[(6 + 2) * 2]), (vec![1, 4, 6, 2], at(1, 0, 5), at(0, 1, 2)));
    let (shape, y) = f(&[step("MaxPool", &["x"], "y", &[wholes("kernel_shape", &[2, 2]), wholes("strides", &[2, 2])])]);
    assert_eq!((shape, y[1]), (vec![1, 2, 2, 3], at(0, 0, 2).max(at(0, 0, 3)).max(at(0, 1, 2)).max(at(0, 1, 3))));
    let (shape, y) = f(&[given("s", &[4], &[1.0, 1.0, 2.0, 2.0]), step("Resize", &["x", "", "s"], "y", &[])]);
    assert_eq!((shape, y[12 * 3 + 5]), (vec![1, 2, 8, 12], at(0, 1, 2)));
    let (shape, y) = f(&[whole("p", &[0, 0, 0, 0, 0, 1, 0, 2]), step("Pad", &["x", "p"], "y", &[])]);
    assert_eq!((shape, y[0], y[6], y[2 * 4 * 8]), (vec![1, 3, 4, 8], at(0, 0, 0), 0.0, 0.0));
    let (shape, y) = f(&[step("Concat", &["x", "x"], "y", &[one("axis", 1)])]);
    assert_eq!((shape, y[48 + 3]), (vec![1, 4, 4, 6], x[3]));
    // rows times a matrix, the shape worked out from the picture's own
    let m = some(48 * 3);
    let shape = [whole("i", &[0]), whole("r", &[-1]), step("Shape", &["x"], "a", &[]), step("Gather", &["a", "i"], "b", &[]), step("Concat", &["b", "r"], "c", &[one("axis", 0)]), step("Reshape", &["x", "c"], "d", &[])].concat();
    let (s, y) = f(&[shape, given("m", &[3, 48], &m), given("b0", &[3], &[1.0, 2.0, 3.0]), step("Gemm", &["d", "m", "b0"], "y", &[one("transB", 1)])]);
    assert_eq!(s, vec![1, 3]);
    near(&y, &(0..3).map(|o| x.iter().zip(&m[o * 48..]).map(|(a, b)| a * b).sum::<f32>() + (o + 1) as f32).collect::<Vec<_>>());
}

#[test]
fn a_number_a_channel_goes_to_its_channel_whatever_the_shape() {
    let x = some(3 * 4);
    for shape in [vec![1i64, 3, 4], vec![1, 3, 2, 2]] {
        let wide = vec![1i64; shape.len() - 2];
        let by = [&[3], wide.as_slice()].concat();
        let f = file(&[1, 3, 2, 2], &[whole("s", &shape), step("Reshape", &["x", "s"], "r", &[]), given("m", &by, &[2.0, 3.0, 4.0]), step("Mul", &["r", "m"], "y", &[])]);
        near(&run([1, 3, 2, 2], &f, &x).1, &x.iter().enumerate().map(|(i, v)| v * [2.0, 3.0, 4.0][i / 4]).collect::<Vec<_>>());
    }
}

/// The steps MediaPipe's networks have besides (Portrait)
#[test]
fn growing_folding_out_summing_and_holding_between_two_ends() {
    let x = some(8 * 2 * 3);
    let f = |parts: &[Vec<u8>]| run([1, 8, 2, 3], &file(&[1, 8, 2, 3], parts), &x);
    let at = |c: usize, h: usize, w: usize| x[(c * 2 + h) * 3 + w];
    // held between two ends, as inputs and as an older file says it; what it was given stays as it was
    let ends = [given("a", &[], &[0.0]), given("b", &[], &[0.5])].concat();
    near(&f(&[ends, step("Clip", &["x", "a", "b"], "c", &[]), step("Add", &["c", "x"], "y", &[])]).1, &x.iter().map(|v| v.clamp(0.0, 0.5) + v).collect::<Vec<_>>());
    let real = |name: &str, v: f32| bytes(5, &[bytes(1, name.as_bytes()), varint(2 << 3 | 5), v.to_le_bytes().to_vec(), number(20, 1)].concat());
    near(&f(&[step("Clip", &["x"], "y", &[real("max", 0.25)])]).1, &x.iter().map(|v| v.min(0.25)).collect::<Vec<_>>());
    // squares of two by two from four channels each, in both orders
    let text = |name: &str, v: &str| bytes(5, &[bytes(1, name.as_bytes()), bytes(4, v.as_bytes()), number(20, 3)].concat());
    for (mode, last) in [("DCR", false), ("CRD", true)] {
        let (shape, y) = f(&[step("DepthToSpace", &["x"], "y", &[one("blocksize", 2), text("mode", mode)])]);
        assert_eq!(shape, [1, 2, 4, 6]);
        for (i, v) in y.iter().enumerate() {
            let (c, h, w) = (i / 24, i / 6 % 4, i % 6);
            let part = (h % 2) * 2 + w % 2;
            assert_eq!(*v, at(if last { c * 4 + part } else { part * 2 + c }, h / 2, w / 2), "{mode} {i}");
        }
    }
    // each place makes a square of its own
    let k = some(8 * 3 * 2 * 2);
    let (shape, y) = f(&[given("k", &[8, 3, 2, 2], &k), given("b", &[3], &[1.0, 2.0, 3.0]), step("ConvTranspose", &["x", "k", "b"], "y", &[wholes("strides", &[2, 2])])]);
    assert_eq!(shape, [1, 3, 4, 6]);
    let made: Vec<f32> = (0..3 * 4 * 6).map(|i| {
        let (c, h, w) = (i / 24, i / 6 % 4, i % 6);
        (0..8).map(|e| at(e, h / 2, w / 2) * k[((e * 3 + c) * 2 + h % 2) * 2 + w % 2]).sum::<f32>() + (c + 1) as f32
    }).collect();
    near(&y, &made);
    // a sum over each dimension in turn, which stays as one, said both ways
    for axis in 1..4 {
        let size = [1, 8, 2, 3];
        let mut left = size;
        left[axis] = 1;
        let mut sums = vec![0.0; left.iter().product()];
        for (i, v) in x.iter().enumerate() {
            let mut w = [0, i / 6, i / 3 % 2, i % 3];
            w[axis] = 0;
            sums[(w[1] * left[2] + w[2]) * left[3] + w[3]] += v;
        }
        for (parts, from) in [(vec![whole("a", &[axis as i64 - 4])], vec!["x", "a"]), (vec![], vec!["x"])] {
            let said = if from.len() == 1 { vec![wholes("axes", &[axis as i64])] } else { vec![] };
            let (shape, y) = f(&[parts.concat(), step("ReduceSum", &from, "s", &said), step("Mul", &["x", "s"], "y", &[])]);
            assert_eq!(shape, size);
            // and multiplied back, one repeated in the middle
            near(&y, &x.iter().enumerate().map(|(i, v)| {
                let mut w = [0, i / 6, i / 3 % 2, i % 3];
                w[axis] = 0;
                v * sums[(w[1] * left[2] + w[2]) * left[3] + w[3]]
            }).collect::<Vec<_>>());
        }
    }
}

#[test]
fn a_picture_grows_smoothly_as_half_pixels_say() {
    let text = |name: &str, v: &str| bytes(5, &[bytes(1, name.as_bytes()), bytes(4, v.as_bytes()), number(20, 3)].concat());
    let (h, w) = (3usize, 4usize);
    let x = some(2 * h * w);
    for by in [2usize, 4, 8] {
        let f = |more: &[Vec<u8>]| file(&[1, 2, h as i64, w as i64], &[given("s", &[4], &[1.0, 1.0, by as f32, by as f32]), step("Resize", &["x", "", "s"], "y", &[vec![text("mode", "linear")], more.to_vec()].concat())]);
        let (shape, y) = run([1, 2, h, w], &f(&[text("coordinate_transformation_mode", "half_pixel")]), &x);
        assert_eq!(shape, [1, 2, h * by, w * by]);
        let made: Vec<f32> = (0..y.len()).map(|i| {
            let (c, j, i) = (i / (h * by * w * by), i / (w * by) % (h * by), i % (w * by));
            let along = |p: usize, n: usize| { let v = ((p as f32 + 0.5) / by as f32 - 0.5).clamp(0.0, (n - 1) as f32); (v as usize, (v as usize + 1).min(n - 1), v.fract()) };
            let ((a, b, t), (l, r, u)) = (along(j, h), along(i, w));
            let at = |h2: usize, w2: usize| x[(c * h + h2) * w + w2];
            (at(a, l) * (1.0 - u) + at(a, r) * u) * (1.0 - t) + (at(b, l) * (1.0 - u) + at(b, r) * u) * t
        }).collect();
        near(&y, &made);
        refused([1, 2, h, w], &f(&[text("coordinate_transformation_mode", "align_corners")]));
    }
}

// Threat: a model file is data of a hostile kind
#[test]
fn a_file_cut_short_or_with_bytes_changed_is_refused_or_still_ends() {
    let good = file(&[1, 2, 8, 8], &[
        given("k", &[4, 2, 3, 3], &some(72)), step("Conv", &["x", "k"], "c", &[wholes("pads", &[1; 4])]), step("Relu", &["c"], "r", &[]),
        whole("s", &[0, -1]), step("Reshape", &["r", "s"], "y", &[]),
    ]);
    let x = some(128);
    assert_eq!(run([1, 2, 8, 8], &good, &x).0, vec![1, 256]);
    for n in 0..good.len() {
        assert!(open(&good[..n], [1, 2, 8, 8], 1).is_err(), "cut at {n}");
    }
    let mut ran = 0;
    for i in 0..good.len() {
        for by in [1u8, 0x80, 0xff] {
            let mut f = good.clone();
            f[i] ^= by;
            if let Ok(mut net) = open(&f, [1, 2, 8, 8], 1) {
                net.run(&x).unwrap().expect("nobody stopped it");
                ran += 1;
            }
        }
    }
    assert!(ran > 0, "a weight changed is another weight");
}

#[test]
fn a_change_in_how_it_is_cut_apart_or_looked_over_is_refused_or_still_ends() {
    let pool = file(&[1, 1, 12, 6], &[
        step("MaxPool", &["x"], "a", &[wholes("kernel_shape", &[3, 2]), wholes("strides", &[2, 1]), wholes("pads", &[1, 1, 1, 0])]),
        step("AveragePool", &["a"], "b", &[wholes("kernel_shape", &[2, 2])]), step("ReduceMean", &["b"], "c", &[wholes("axes", &[1, -1])]), step("HardSigmoid", &["c"], "y", &[]),
    ]);
    let x = some(72);
    for good in [looks(), pool] {
        run([1, 1, 12, 6], &good, &x);
        let mut ran = 0;
        for (i, by) in (0..good.len()).flat_map(|i| [1u8, 0x80, 0xff].map(|by| (i, by))) {
            let mut f = good.clone();
            f[i] ^= by;
            if let Ok(mut net) = open(&f, [1, 1, 12, 6], 1) {
                net.run(&x).unwrap().expect("nobody stopped it");
                // and made ready again, for a smaller picture
                if net.shape([1, 1, 6, 6]).is_ok() {
                    net.run(&x[..36]).unwrap().expect("nobody stopped it");
                }
                ran += 1;
            }
        }
        assert!(ran > 0);
    }
}

#[test]
fn a_file_that_asks_for_too_much_is_refused_before_any_room_is_made() {
    let at = [1, 1, 8, 8];
    let f = |parts: &[Vec<u8>]| file(&[1, 1, 8, 8], parts);
    // a tensor that says it is huge, with nothing in it
    assert!(refused(at, &f(&[given("k", &[1 << 20, 1 << 20, 3, 3], &[]), step("Conv", &["x", "k"], "y", &[])])).len() > 1);
    // each step twice as large as the one before
    let mut grow = vec![given("s", &[4], &[1.0, 1.0, 64.0, 64.0])];
    for i in 0..4 {
        let (from, to) = (if i == 0 { "x".into() } else { format!("t{i}") }, if i == 3 { "y".into() } else { format!("t{}", i + 1) });
        grow.push(step("Resize", &[&from, "", "s"], &to, &[]));
    }
    assert!(refused(at, &f(&grow)).contains("memory"));
    // dimensions that multiply past the end of a number, and below nought
    for shape in [[i64::MAX, 2, 2, 2], [-1, 1, 1, 1], [0, 1, 1, 1]] {
        refused(at, &f(&[given("k", &shape, &[1.0]), step("Conv", &["x", "k"], "y", &[])]));
    }
    for bad in [wholes("pads", &[-1; 4]), wholes("strides", &[0, 0]), wholes("strides", &[i64::MAX, 1]), wholes("dilations", &[1 << 40, 1]), one("group", -3)] {
        refused(at, &f(&[given("k", &[1, 1, 1, 1], &[1.0]), step("Conv", &["x", "k"], "y", &[bad])]));
    }
    refused(at, &f(&[whole("s", &[-1, -1]), step("Reshape", &["x", "s"], "y", &[])]));
    refused(at, &f(&[whole("s", &[3, 7]), step("Reshape", &["x", "s"], "y", &[])]));
}

#[test]
fn nothing_in_a_file_is_run_and_nothing_outside_it_is_read() {
    let at = [1, 1, 8, 8];
    let f = |parts: &[Vec<u8>]| file(&[1, 1, 8, 8], parts);
    assert!(refused(at, &f(&[step("PyOp", &["x"], "y", &[])])).contains("PyOp"));
    let inner = bytes(5, &[bytes(1, b"body"), bytes(6, &[]), number(20, 5)].concat());
    assert!(refused(at, &f(&[step("Loop", &["x"], "y", &[inner])])).contains("program of its own"));
    let domain = bytes(1, &[bytes(1, b"x"), bytes(2, b"y"), bytes(4, b"Relu"), bytes(7, b"my.company")].concat());
    assert!(refused(at, &f(&[domain])).contains("maker's program"));
    assert!(refused(at, &[f(&[step("Relu", &["x"], "y", &[])]), bytes(25, b"")].concat()).contains("functions"));
    // its numbers in another file, by a path
    let outside = bytes(5, &[number(1, 1), number(2, 1), bytes(8, b"k"), bytes(13, &[bytes(1, b"location"), bytes(2, b"/etc/passwd")].concat()), number(14, 1)].concat());
    assert!(refused(at, &f(&[outside, step("Mul", &["x", "k"], "y", &[])])).contains("another file"));
    // a number that is none
    assert!(refused(at, &f(&[given("k", &[1], &[f32::NAN]), step("Mul", &["x", "k"], "y", &[])])).contains("none"));
    // something asked for that was never made, and a picture of another size
    refused(at, &f(&[step("Relu", &["z"], "y", &[])]));
    refused([1, 3, 8, 8], &f(&[step("Relu", &["x"], "y", &[])]));
    assert!(open(&f(&[step("Relu", &["x"], "y", &[])]), at, 1).unwrap().run(&[0.0; 5]).is_err());
    assert!(onnx::read(&[]).is_err() && onnx::read(b"GGUF").is_err());
}

/// What ONNX Runtime said to the same numbers (data/nets.txt: the network, its output, how many numbers, every how
/// many-th is written, their usual size, twelve of them)
#[test]
fn a_makers_own_file_gives_what_the_makers_runtime_gives() {
    for (name, path, shape, less, over) in [
        ("finder", common::face_finder(), [1, 3, 160, 160], 0.0, 1.0), ("points", common::face_points(), [1, 256, 256, 3], -1.0, 2.0),
        ("sface", common::sface(), [1, 3, 112, 112], -1.0, 1.0 / 127.5), ("auraface", common::auraface(), [1, 3, 112, 112], 0.0, 1.0),
    ] {
        let input: Vec<f32> = (0..shape.iter().product()).map(|i: usize| (((i * 7919 + 13) % 101) as f32 / 50.0 - 1.0 - less) / over).collect();
        let out = open(&std::fs::read(path).unwrap(), shape, 4).unwrap().run(&input).unwrap().expect("nobody stopped it");
        let mut told = 0;
        for line in include_str!("data/nets.txt").lines().filter(|l| l.split(' ').next() == Some(name)) {
            let p: Vec<&str> = line.split(' ').collect();
            let (_, _, v) = out.iter().find(|o| o.0 == p[1]).unwrap();
            let (every, size) = (p[3].parse::<usize>().unwrap(), p[4].parse::<f32>().unwrap().max(1e-3));
            assert_eq!(v.len(), p[2].parse::<usize>().unwrap(), "{line}");
            for (ours, theirs) in v.iter().step_by(every).zip(&p[5..]) {
                let theirs: f32 = theirs.parse().unwrap();
                assert!((ours - theirs).abs() < 1e-3 * size, "{name} {}: {ours} and {theirs}, of {size}", p[1]);
            }
            told += 1;
        }
        assert_eq!(told, out.len(), "{name}");
    }
}

/// The same of the two that read text (data/textnets.txt: the network, a place in its answer, the number there), which take
/// a picture of any size: also after one of another
#[test]
fn the_readers_of_text_give_what_the_makers_runtime_gives_at_any_size() {
    for (name, path, shape, before) in [("det", common::text_finder(), [1, 3, 320, 480], [1, 3, 64, 96]), ("rec", common::text_reader(), [1, 3, 48, 416], [1, 3, 48, 320])] {
        let input: Vec<f32> = (0..shape.iter().product()).map(|i: usize| ((i * 7919) % 257) as f32 / 128.0 - 1.0).collect();
        let mut net = open(&std::fs::read(path).unwrap(), before, 4).unwrap();
        net.run(&input[..before.iter().product()]).unwrap();
        net.shape(shape).unwrap();
        for _ in 0..2 {
            let out = net.run(&input).unwrap().expect("nobody stopped it").remove(0).2;
            let said = include_str!("data/textnets.txt").lines().filter_map(|l| l.strip_prefix(name)).map(|l| l.trim().split_once(' ').unwrap());
            let off = said.map(|(at, v)| (out[at.parse::<usize>().unwrap()] - v.parse::<f32>().unwrap()).abs()).collect::<Vec<_>>();
            assert!(off.len() > 100 && off.iter().all(|o| *o < 2e-4), "{name}: {off:?}");
        }
    }
}

#[test]
fn what_a_reader_of_text_asks_for_does_what_it_says() {
    let x = some(2 * 4 * 6);
    let f = |parts: &[Vec<u8>]| run([1, 2, 4, 6], &file(&[1, 2, 4, 6], parts), &x);
    let all = |g: &dyn Fn(f32) -> f32| x.iter().map(|v| g(*v)).collect::<Vec<_>>();
    let num = |n: &str, v: f32| given(n, &[], &[v]);
    // one thing with another: taken from it, divided by it; a smaller one goes over the larger
    let abs = [step("Mul", &["x", "x"], "q", &[]), num("t", 1.0), step("Add", &["q", "t"], "p", &[])].concat();
    near(&f(&[abs.clone(), step("Sub", &["x", "p"], "y", &[])]).1, &all(&|v| v - v * v - 1.0));
    near(&f(&[abs.clone(), step("Div", &["x", "p"], "y", &[])]).1, &all(&|v| v / (v * v + 1.0)));
    near(&f(&[num("t", 4.0), step("Div", &["x", "t"], "y", &[])]).1, &all(&|v| v / 4.0));
    near(&f(&[num("t", 2.0), step("Pow", &["x", "t"], "q", &[]), step("Sqrt", &["q"], "y", &[])]).1, &all(&f32::abs));
    near(&f(&[step("HardSigmoid", &["x"], "y", &[])]).1, &all(&|v| (0.2 * v + 0.5).clamp(0.0, 1.0)));
    // the makers' five steps of a GELU, known by what they do and not by their names
    let gelu = |one: f32| [num("r", std::f32::consts::SQRT_2), num("o", one), num("h", 0.5), step("Div", &["x", "r"], "a", &[]), step("Erf", &["a"], "b", &[]), step("Add", &["b", "o"], "c", &[]), step("Mul", &["x", "c"], "d", &[]), step("Mul", &["d", "h"], "y", &[])].concat();
    let y = f(&[gelu(1.0)]).1;
    // (the normal distribution's own numbers at these places)
    for (v, want) in [(-1.0, -0.158655), (0.0, 0.0), (0.5, 0.345731), (1.0, 0.841345)] {
        for (at, _) in x.iter().enumerate().filter(|(_, x)| (**x - v).abs() < 1e-6) {
            assert!((y[at] - want).abs() < 1e-5, "{v}: {}", y[at]);
        }
    }
    assert!(refused([1, 2, 4, 6], &file(&[1, 2, 4, 6], &[gelu(2.0)])).contains("Erf"), "another sum is no GELU");
    // the middle of some dimensions, each staying as one
    let mid = |v: &[usize]| v.iter().map(|i| x[*i]).sum::<f32>() / v.len() as f32;
    let (shape, y) = f(&[step("ReduceMean", &["x"], "y", &[wholes("axes", &[2, 3])])]);
    assert_eq!(shape, [1, 2, 1, 1]);
    near(&y, &[mid(&(0..24).collect::<Vec<_>>()), mid(&(24..48).collect::<Vec<_>>())]);
    let (shape, y) = f(&[step("ReduceMean", &["x"], "y", &[wholes("axes", &[-2])])]);
    assert_eq!(shape, [1, 2, 1, 6]);
    near(&y[1..2], &[mid(&[1, 7, 13, 19])]);
}

#[test]
fn a_kernel_past_the_edge_counts_only_what_is_there() {
    let x = some(5 * 7);
    for (op, name) in [(0, "MaxPool"), (1, "AveragePool")] {
        for (pads, stride) in [([1, 1, 1, 1], 1), ([0, 1, 1, 0], 2), ([0, 0, 0, 0], 3)] {
            let f = file(&[1, 1, 5, 7], &[step(name, &["x"], "y", &[wholes("kernel_shape", &[3, 2]), wholes("strides", &[stride as i64; 2]), wholes("pads", &pads)])]);
            let [top, left, bottom, right] = pads.map(|p| p as usize);
            let (high, wide) = ((5 + top + bottom - 3) / stride + 1, (7 + left + right - 2) / stride + 1);
            let mut want = Vec::new();
            for (j, i) in (0..high).flat_map(|j| (0..wide).map(move |i| (j, i))) {
                let seen: Vec<f32> = (0..3).flat_map(|a| (0..2).map(move |b| ((j * stride + a).wrapping_sub(top), (i * stride + b).wrapping_sub(left)))).filter(|(y, z)| *y < 5 && *z < 7).map(|(y, z)| x[y * 7 + z]).collect();
                want.push(if op == 0 { seen.iter().copied().fold(f32::MIN, f32::max) } else { seen.iter().sum::<f32>() / seen.len() as f32 });
            }
            let (shape, y) = run([1, 1, 5, 7], &f, &x);
            assert_eq!(shape, [1, 1, high, wide]);
            near(&y, &want);
        }
    }
    // one that could see nothing of the picture
    refused([1, 1, 5, 7], &file(&[1, 1, 5, 7], &[step("MaxPool", &["x"], "y", &[wholes("kernel_shape", &[2, 2]), wholes("pads", &[2, 0, 0, 0])])]));
}

/// Queries and keys as the makers lay them out: five dimensions, one of them one, cut apart and multiplied
fn looks() -> Vec<u8> {
    file(&[1, 1, 12, 6], &[
        whole("s", &[1, 6, 3, 2, 2]), step("Reshape", &["x", "s"], "five", &[]), step("Transpose", &["five"], "t", &[wholes("perm", &[2, 0, 3, 1, 4])]),
        whole("n0", &[0]), whole("n1", &[1]), whole("n2", &[2]), whole("a", &[0]),
        step("Slice", &["t", "n0", "n1", "a"], "q5", &[]), step("Squeeze", &["q5", "a"], "q", &[]),
        step("Slice", &["t", "n1", "n2", "a"], "k5", &[]), step("Squeeze", &["k5", "a"], "k", &[]),
        step("Transpose", &["k"], "kt", &[wholes("perm", &[0, 1, 3, 2])]), step("MatMul", &["q", "kt"], "y", &[]),
    ])
}

#[test]
fn what_looks_at_every_place_of_a_line_at_once() {
    let x = some(12 * 6);
    let f = looks();
    let (shape, y) = run([1, 1, 12, 6], &f, &x);
    assert_eq!(shape, [1, 2, 6, 6]);
    // [place, which of three, head, number]
    let at = |p: usize, w: usize, h: usize, n: usize| x[((p * 3 + w) * 2 + h) * 2 + n];
    let mut want = Vec::new();
    for (h, i, j) in (0..2).flat_map(|h| (0..6).flat_map(move |i| (0..6).map(move |j| (h, i, j)))) {
        want.push((0..2).map(|n| at(i, 0, h, n) * at(j, 1, h, n)).sum::<f32>());
    }
    near(&y, &want);
    // one matrix for every row
    let m = some(6 * 3);
    let (shape, y) = run([1, 1, 12, 6], &file(&[1, 1, 12, 6], &[given("m", &[6, 3], &m), step("MatMul", &["x", "m"], "y", &[])]), &x);
    assert_eq!(shape, [1, 1, 12, 3]);
    near(&y, &(0..36).map(|i| (0..6).map(|n| x[i / 3 * 6 + n] * m[n * 3 + i % 3]).sum()).collect::<Vec<_>>());
    for s in [[6i64, 3], [5, 6]] {
        refused([1, 1, 12, 6], &file(&[1, 1, 12, 6], &[whole("s", &[1, 1, 72 / s[0].max(1), s[0]]), step("Reshape", &["x", "s"], "z", &[]), step("MatMul", &["x", "z"], "y", &[])]));
    }
}

#[test]
fn a_picture_of_another_size_uses_the_same_weights_and_the_same_bounds() {
    let (k, norm) = (some(4 * 9), [given("s", &[4], &[1.0, 2.0, 3.0, 4.0]), given("b", &[4], &[0.5; 4]), given("m", &[4], &[0.1; 4]), given("v", &[4], &[1.0; 4])].concat());
    // the size is left open, as the makers write it: no dimension of "x" is said
    let parts = [given("k", &[4, 1, 3, 3], &k), norm, step("Conv", &["x", "k"], "c", &[wholes("pads", &[1; 4])]), step("BatchNormalization", &["c", "s", "b", "m", "v"], "n", &[]), step("GlobalAveragePool", &["n"], "g", &[]), step("Mul", &["n", "g"], "o", &[]), step("ReduceMean", &["o"], "h", &[wholes("axes", &[2, 3])]), step("Sub", &["o", "h"], "y", &[])].concat();
    let dims: Vec<u8> = [bytes(1, &number(1, 1)), bytes(1, &number(1, 1)), bytes(1, &bytes(2, b"h")), bytes(1, &bytes(2, b"w"))].concat();
    let open_size = bytes(11, &[bytes(1, b"x"), bytes(2, &bytes(1, &[number(1, 1), bytes(2, &dims)].concat()))].concat());
    let f = bytes(7, &[parts, open_size, value(12, "y", &[])].concat());
    let mut net = open(&f, [1, 1, 8, 8], 2).unwrap();
    for (h, w) in [(8, 8), (16, 5), (3, 40), (8, 8)] {
        let x = some(h * w);
        net.shape([1, 1, h, w]).unwrap();
        let out = net.run(&x).unwrap().unwrap().remove(0);
        assert_eq!(out.1, [1, 4, h, w]);
        near(&out.2, &run([1, 1, h, w], &f, &x).1);
        assert!(net.run(&some(h * w + 1)).is_err(), "a picture of the size before");
    }
    // one number for every place, where the places are as many as the picture is wide
    let wide = [given("t", &[], &[3.0]), step("Transpose", &["x"], "a", &[wholes("perm", &[0, 3, 1, 2])]), step("Mul", &["a", "t"], "y", &[])].concat();
    let wide = bytes(7, &[wide, bytes(11, &[bytes(1, b"x"), bytes(2, &bytes(1, &[number(1, 1), bytes(2, &dims)].concat()))].concat()), value(12, "y", &[])].concat());
    let mut other = open(&wide, [1, 1, 2, 3], 1).unwrap();
    other.shape([1, 1, 2, 5]).unwrap();
    assert_eq!(other.run(&some(10)).unwrap().unwrap()[0].2[1], some(10)[5] * 3.0);
    // too large is refused as it is at first, and what was right before is right after
    assert!(net.shape([1, 1, 1 << 15, 1 << 15]).unwrap_err().contains("memory"));
    assert!(net.shape([1, 2, 8, 8]).is_err() && net.shape([1, 1, 0, 8]).is_err());
    net.shape([1, 1, 5, 5]).unwrap();
    assert!(net.run(&some(25)).unwrap().is_some());
}

#[test]
fn it_stops_at_once_when_somebody_wants_the_processor() {
    // a second's work and more, in steps of a few thousandths
    let mut parts = vec![given("k", &[32, 32, 3, 3], &[0.01; 32 * 32 * 9]), given("first", &[32, 1, 1, 1], &[1.0; 32]), step("Conv", &["x", "first"], "t0", &[])];
    for i in 0..60 {
        parts.push(step("Conv", &[&format!("t{i}"), "k"], &if i == 59 { "y".into() } else { format!("t{}", i + 1) }, &[wholes("pads", &[1; 4])]));
    }
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut net = Net::open(onnx::read(&file(&[1, 1, 256, 256], &parts)).unwrap(), [1, 1, 256, 256], 2, stop.clone()).unwrap();
    let x = some(256 * 256);
    let t = std::time::Instant::now();
    assert!(net.run(&x).unwrap().is_some());
    let whole = t.elapsed();
    let asked = std::thread::scope(|s| {
        s.spawn(|| { std::thread::sleep(whole / 10); stop.store(true, std::sync::atomic::Ordering::Relaxed); });
        let t = std::time::Instant::now();
        assert!(net.run(&x).unwrap().is_none(), "stopped, and it does not say that it failed");
        t.elapsed()
    });
    assert!(asked < whole / 2, "{asked:?} of {whole:?}");
    assert!(net.run(&x).unwrap().is_none(), "none begins while it is asked to stop");
    stop.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(net.run(&x).unwrap().is_some());
}
