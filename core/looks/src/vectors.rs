//! Vectors kept in one byte a number, and the nearest of many. A vector has
//! length one, so how near two are is the sum of their numbers' products.

/// One byte a number: its largest is 127, so two kept so are compared with
/// what each was made smaller by taken back
#[derive(Clone, Debug, PartialEq)]
pub struct Small {
    pub by: f32,
    pub of: Vec<i8>,
}

/// None: nothing but noughts, or not numbers, which no picture gives
pub fn small(v: &[f32]) -> Option<Small> {
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let most = v.iter().fold(0f32, |m, x| m.max(x.abs()));
    if !long.is_finite() || long <= f32::MIN_POSITIVE {
        return None;
    }
    Some(Small { by: most / long / 127.0, of: v.iter().map(|x| (x / most * 127.0).round() as i8).collect() })
}

/// Many vectors of one model, one after the other
#[derive(Clone, Debug, Default)]
pub struct Many {
    wide: usize,
    by: Vec<f32>,
    of: Vec<i8>,
}

impl Many {
    pub fn new(wide: usize) -> Many {
        Many { wide, by: Vec::new(), of: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.by.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }

    /// Whether it was of this model's width, and is here now
    pub fn push(&mut self, v: &Small) -> bool {
        let fits = v.of.len() == self.wide && v.by.is_finite();
        if fits {
            self.by.push(v.by);
            self.of.extend(&v.of);
        }
        fits
    }

    /// Without those `keep` says no to, by their places
    pub fn keep(&mut self, keep: impl Fn(usize) -> bool) {
        let mut to = 0;
        for i in (0..self.len()).filter(|i| keep(*i)) {
            self.by[to] = self.by[i];
            self.of.copy_within(i * self.wide..(i + 1) * self.wide, to * self.wide);
            to += 1;
        }
        self.by.truncate(to);
        self.of.truncate(to * self.wide);
    }

    /// How near each is to `v`, in their order, on up to `threads` threads
    pub fn near(&self, v: &Small, threads: usize) -> Vec<f32> {
        if v.of.len() != self.wide || self.is_empty() {
            return Vec::new();
        }
        let mut out = vec![0f32; self.len()];
        // one thread for each 20,000: less is done before another has begun
        let each = self.len().div_ceil(threads.clamp(1, self.len().div_ceil(20_000)));
        std::thread::scope(|s| {
            let mut parts = out.chunks_mut(each).zip(self.of.chunks(each * self.wide)).zip(self.by.chunks(each));
            let first = parts.next();
            for ((out, of), by) in parts {
                s.spawn(move || compare(out, of, by, v));
            }
            if let Some(((out, of), by)) = first {
                compare(out, of, by, v);
            }
        });
        out
    }
}

fn compare(out: &mut [f32], of: &[i8], by: &[f32], v: &Small) {
    for ((out, row), by) in out.iter_mut().zip(of.chunks_exact(v.of.len())).zip(by) {
        *out = dot(row, &v.of) as f32 * by * v.by;
    }
}

fn dot(a: &[i8], b: &[i8]) -> i32 {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { dot_wide(a, b) };
    }
    plain(a, b)
}

// written so that the compiler does many at once
#[inline(always)]
fn plain(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(a, b)| i32::from(i16::from(*a) * i16::from(*b))).sum()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn dot_wide(a: &[i8], b: &[i8]) -> i32 {
    plain(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    // numbers in no order, the same each time
    fn some(n: usize, mut seed: u64) -> Vec<f32> {
        (0..n).map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 40) as f32 / (1u64 << 23) as f32 - 1.0
        }).collect()
    }
    fn near(a: &[f32], b: &[f32]) -> f32 {
        let long = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>() / long(a) / long(b)
    }

    #[test]
    fn one_byte_a_number_says_how_near_two_are_on_any_number_of_threads() {
        let all: Vec<Vec<f32>> = (0..45_000).map(|n| some(24, n)).collect();
        let mut many = Many::new(24);
        all.iter().for_each(|v| assert!(many.push(&small(v).unwrap())));
        let q = some(24, 9_999_999);
        let got = many.near(&small(&q).unwrap(), 4);
        assert_eq!(got, many.near(&small(&q).unwrap(), 1));
        for (v, got) in all.iter().zip(&got) {
            assert!((near(v, &q) - got).abs() < 0.02, "{} {got}", near(v, &q));
        }
    }

    #[test]
    fn what_is_no_vector_of_this_model_is_not_taken() {
        let mut many = Many::new(3);
        assert!(small(&[0.0; 3]).is_none() && small(&[f32::NAN, 1.0]).is_none() && small(&[f32::INFINITY, 1.0]).is_none());
        assert!(!many.push(&small(&[1.0, 2.0]).unwrap()) && many.is_empty());
        assert!(many.push(&small(&[1.0, 2.0, 3.0]).unwrap()));
        assert!(many.near(&small(&[1.0, 2.0]).unwrap(), 1).is_empty(), "numbers of another model are never compared");
    }

    #[test]
    #[ignore = "prints how long comparing takes: cargo test --release -p commonty-looks -- --ignored --nocapture how_long"]
    fn how_long_many_vectors_take() {
        let v = small(&some(768, 7)).unwrap();
        for n in [20_000, 100_000] {
            let mut many = Many::new(768);
            (0..n).for_each(|_| assert!(many.push(&v)));
            for threads in [1, 2, 4] {
                let mut took: Vec<_> = (0..40).map(|_| {
                    let t = std::time::Instant::now();
                    assert_eq!(many.near(&v, threads).len(), n);
                    t.elapsed()
                }).collect();
                took.sort();
                println!("{n} vectors, {threads} threads: {:.1} ms, the slowest of 40 {:.1} ms", took[20].as_secs_f64() * 1e3, took[39].as_secs_f64() * 1e3);
            }
        }
    }
}
